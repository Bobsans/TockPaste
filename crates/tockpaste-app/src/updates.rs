use std::{
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
    time::{Duration, Instant},
};

use eframe::egui;
use semver::Version;
use serde::Deserialize;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

const ENDPOINT: &str = "https://api.github.com/repos/Bobsans/TockPaste/releases/latest";
const INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);
const MAX_RESPONSE: u64 = 512 * 1024;

#[derive(Debug, PartialEq)]
pub struct Release {
    pub version: Version,
    pub url: String,
}

type Outcome = Result<Option<Release>, ()>;

fn parse_release(bytes: &[u8], current: &Version) -> Outcome {
    #[derive(Deserialize)]
    struct Metadata {
        tag_name: String,
        draft: bool,
        prerelease: bool,
    }

    let Metadata {
        tag_name,
        draft,
        prerelease,
    } = serde_json::from_slice(bytes).map_err(|_| ())?;
    let version =
        Version::parse(tag_name.strip_prefix('v').unwrap_or(&tag_name)).map_err(|_| ())?;
    if draft || prerelease || !version.pre.is_empty() {
        return Err(());
    }
    if !version.cmp_precedence(current).is_gt() {
        return Ok(None);
    }
    // Only use the validated SemVer tag. Never follow URLs supplied in release metadata.
    Ok(Some(Release {
        version,
        url: format!("https://github.com/Bobsans/TockPaste/releases/tag/{tag_name}"),
    }))
}

fn fetch_latest() -> Outcome {
    let agent = ureq::Agent::config_builder()
        .tls_config(
            TlsConfig::builder()
                .provider(TlsProvider::NativeTls)
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .https_only(true)
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(12)))
        .user_agent("TockPaste")
        .build()
        .new_agent();
    let mut response = agent
        .get(ENDPOINT)
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|_| ())?;
    if response.status() != 200 {
        return Err(());
    }
    let bytes = response
        .body_mut()
        .with_config()
        .limit(MAX_RESPONSE)
        .read_to_vec()
        .map_err(|_| ())?;
    parse_release(&bytes, &Version::parse(env!("CARGO_PKG_VERSION")).unwrap())
}

struct Request {
    receive: Receiver<Outcome>,
    manual: bool,
}

pub struct Checker {
    next_check: Instant,
    request: Option<Request>,
    pub available: Option<Release>,
    pub dismissed: bool,
    pub status: Option<&'static str>,
}

impl Checker {
    pub fn portable() -> Option<Self> {
        #[cfg(windows)]
        let packaged = crate::platform::is_packaged();
        #[cfg(not(windows))]
        let packaged = Ok(false);
        Self::for_installation(packaged)
    }

    fn for_installation(packaged: std::io::Result<bool>) -> Option<Self> {
        // An unknown package identity must never enable an external update channel.
        (!packaged.ok()?).then(Self::new)
    }

    fn new() -> Self {
        Self {
            next_check: Instant::now(),
            request: None,
            available: None,
            dismissed: false,
            status: None,
        }
    }

    pub fn checking(&self) -> bool {
        self.request.is_some()
    }

    pub fn tick(&mut self, ctx: &egui::Context, automatic: bool) {
        self.poll();
        if automatic {
            if Instant::now() >= self.next_check && !self.checking() {
                self.start(ctx, false);
            }
            if let Some(delay) = self.next_check.checked_duration_since(Instant::now()) {
                ctx.request_repaint_after(delay);
            }
        }
    }

    pub fn start(&mut self, ctx: &egui::Context, manual: bool) {
        if let Some(request) = &mut self.request {
            request.manual |= manual;
            return;
        }
        self.status = None;
        self.next_check = Instant::now() + INTERVAL;
        let (send, receive) = mpsc::channel();
        self.request = Some(Request { receive, manual });
        let wake = ctx.clone();
        if thread::Builder::new()
            .name("update-check".into())
            .spawn(move || {
                let _ = send.send(fetch_latest());
                wake.request_repaint_of(egui::ViewportId::ROOT);
            })
            .is_err()
        {
            self.poll();
        }
        ctx.request_repaint();
    }

    fn poll(&mut self) {
        let Some(request) = &self.request else { return };
        let outcome = match request.receive.try_recv() {
            Ok(outcome) => outcome,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err(()),
        };
        let manual = request.manual;
        self.request = None;
        match outcome {
            Ok(Some(release)) => {
                if self.available.as_ref() != Some(&release) {
                    self.dismissed = false;
                }
                self.available = Some(release);
            }
            Ok(None) => {
                self.available = None;
                self.status = manual.then_some("updates_current");
            }
            Err(()) => self.status = manual.then_some("updates_failed"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packaged_and_unidentified_installations_have_no_checker() {
        assert!(Checker::for_installation(Ok(true)).is_none());
        assert!(Checker::for_installation(Err(std::io::Error::other("unknown"))).is_none());
        assert!(Checker::for_installation(Ok(false)).is_some());
    }

    #[test]
    fn disabled_and_not_yet_due_checks_do_not_start_requests() {
        let ctx = egui::Context::default();
        let mut checker = Checker::new();
        checker.tick(&ctx, false);
        assert!(!checker.checking());
        checker.next_check = Instant::now() + INTERVAL;
        checker.tick(&ctx, true);
        assert!(!checker.checking());
    }

    #[test]
    fn manual_check_can_reuse_a_background_request() {
        let (send, receive) = mpsc::channel();
        let mut checker = Checker::new();
        checker.request = Some(Request {
            receive,
            manual: false,
        });
        checker.start(&egui::Context::default(), true);
        send.send(Ok(None)).unwrap();
        checker.poll();
        assert_eq!(checker.status, Some("updates_current"));
    }

    fn parse(tag: &str, draft: bool, prerelease: bool) -> Outcome {
        let json = serde_json::json!({
            "tag_name": tag, "draft": draft, "prerelease": prerelease,
            "html_url": "https://example.org/other",
        });
        parse_release(json.to_string().as_bytes(), &Version::new(1, 9, 0))
    }

    #[test]
    fn only_newer_stable_versions_link_to_the_project() {
        for tag in ["v1.10.0", "2.0.0"] {
            let release = parse(tag, false, false).unwrap().unwrap();
            assert_eq!(
                release.url,
                format!("https://github.com/Bobsans/TockPaste/releases/tag/{tag}")
            );
        }
        for tag in ["v1.9.0", "1.9.0+build", "v0.9.9"] {
            assert_eq!(parse(tag, false, false), Ok(None));
        }
        for tag in ["v2.0.0-rc.1", "v2.0.0/../", "v2", "latest"] {
            assert!(parse(tag, false, false).is_err());
        }
        assert!(parse("v2.0.0", true, false).is_err());
        assert!(parse("v2.0.0", false, true).is_err());
        assert!(parse_release(b"{}", &Version::new(1, 0, 0)).is_err());
    }

    #[test]
    fn only_manual_checks_report_failures_or_current_versions() {
        let mut checker = Checker::new();
        for manual in [false, true] {
            for (result, key) in [(Err(()), "updates_failed"), (Ok(None), "updates_current")] {
                let (send, receive) = mpsc::channel();
                checker.request = Some(Request { receive, manual });
                send.send(result).unwrap();
                checker.poll();
                assert_eq!(checker.status, manual.then_some(key));
                assert!(!checker.checking());
            }
        }
    }

    #[test]
    fn dismissed_release_stays_hidden_until_the_next_version() {
        let mut checker = Checker::new();
        for (tag, hidden) in [("v2.0.0", false), ("v2.0.0", true), ("v2.1.0", false)] {
            let (send, receive) = mpsc::channel();
            checker.request = Some(Request {
                receive,
                manual: false,
            });
            send.send(parse(tag, false, false)).unwrap();
            checker.poll();
            assert_eq!(checker.dismissed, hidden);
            checker.dismissed = true;
        }
    }

    #[test]
    #[ignore = "contacts the public GitHub Releases API"]
    fn github_release_metadata() {
        fetch_latest().expect("GitHub should return stable release metadata");
    }
}
