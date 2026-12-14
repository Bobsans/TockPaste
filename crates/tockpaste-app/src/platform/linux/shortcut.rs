use std::{
    io::{self, Read},
    os::{fd::OwnedFd, unix::net::UnixStream},
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use super::{Event, Events, Message};

pub(super) struct Task {
    stop: Arc<AtomicBool>,
    worker: Option<thread::JoinHandle<()>>,
}

impl Task {
    pub fn start(
        events: Events,
        run: impl FnOnce(&Runner) -> Event + Send + 'static,
    ) -> Result<Self, Message> {
        let stop = Arc::new(AtomicBool::new(false));
        let cancel = stop.clone();
        let worker = thread::Builder::new()
            .name("desktop-shortcut".into())
            .spawn(move || {
                let event = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    run(&Runner::new(cancel))
                }))
                .unwrap_or_else(|_| Event::ShortcutFailed(Message::new("shortcut_partial"), None));
                events.send(event);
            })
            .map_err(|_| Message::new("job_start_error"))?;
        Ok(Self {
            stop,
            worker: Some(worker),
        })
    }

    pub fn complete(mut self) {
        // The outcome is already queued. Never wait for a repaint from the UI thread.
        self.worker.take();
    }
}

impl Drop for Task {
    fn drop(&mut self) {
        if let Some(worker) = self.worker.take() {
            self.stop.store(true, Ordering::Release);
            let _ = worker.join();
        }
    }
}

const MAX_OUTPUT: usize = 256 * 1024;

pub(super) struct Runner {
    stop: Arc<AtomicBool>,
    deadline: Instant,
}

impl Runner {
    pub fn new(stop: Arc<AtomicBool>) -> Self {
        Self {
            stop,
            deadline: Instant::now() + Duration::from_secs(10),
        }
    }

    pub fn cleanup() -> Self {
        Self {
            stop: Arc::default(),
            deadline: Instant::now() + Duration::from_secs(3),
        }
    }

    fn expired(&self) -> bool {
        self.stop.load(Ordering::Acquire) || Instant::now() >= self.deadline
    }

    pub fn run(&self, program: &str, args: &[&str]) -> Option<String> {
        if self.expired() {
            return None;
        }
        // Drain output while polling. A stalled child or an inherited stdout must
        // never prevent cancellation or keep the desktop event loop waiting.
        let (mut output, writer) = UnixStream::pair().ok()?;
        output.set_nonblocking(true).ok()?;
        let mut child = Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::from(OwnedFd::from(writer)))
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let mut bytes = Vec::new();
        let mut buf = [0; 4096];
        let mut exited = false;
        while !self.expired() {
            match output.read(&mut buf) {
                Ok(0) => {}
                Ok(n) if bytes.len() + n <= MAX_OUTPUT => {
                    bytes.extend_from_slice(&buf[..n]);
                    continue;
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                _ => break,
            }
            if exited {
                return Some(String::from_utf8(bytes).ok()?.trim().to_owned());
            }
            match child.try_wait() {
                Ok(None) => thread::sleep(Duration::from_millis(5)),
                Ok(Some(status)) if status.success() => exited = true,
                _ => break,
            }
        }
        let _ = child.kill();
        let _ = child.wait();
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setup_returns_before_the_worker_finishes_and_sends_one_outcome() {
        use std::sync::mpsc;
        let (tx, rx) = mpsc::channel();
        let events = Events {
            ctx: super::super::super::UiContext::from(&eframe::egui::Context::default()),
            tx,
        };
        let (resume, wait) = mpsc::channel();
        let task = Task::start(events, move |_| {
            wait.recv_timeout(Duration::from_secs(5)).unwrap();
            Event::ShortcutSaved("Ctrl+Alt+Y".into())
        })
        .unwrap();
        assert!(rx.try_recv().is_err());
        resume.send(()).unwrap();
        assert!(
            matches!(rx.recv_timeout(Duration::from_secs(5)), Ok(Event::ShortcutSaved(key)) if key == "Ctrl+Alt+Y")
        );
        task.complete();
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn child_output_is_bounded_and_timeout_reaps_the_process() {
        let mut runner = Runner::new(Arc::default());
        assert_eq!(runner.run("printf", &["%s", "a b"]).as_deref(), Some("a b"));
        assert_eq!(runner.run("false", &[]), None);
        assert!(runner.run("yes", &[]).is_none());
        let start = Instant::now();
        runner.deadline = start + Duration::from_millis(75);
        assert_eq!(runner.run("sleep", &["10"]), None);
        assert!(start.elapsed() < Duration::from_secs(3));
        runner.stop.store(true, Ordering::Release);
        runner.deadline = Instant::now() + Duration::from_secs(10);
        assert_eq!(runner.run("true", &[]), None);
    }
}
