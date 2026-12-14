//! Opt-in integration tests for an installed MSIX in a disposable Windows Sandbox.
use super::*;
use crate::platform::autostart;
use tockpaste_core::{Record, Vault};
use windows_sys::Win32::System::DataExchange::IsClipboardFormatAvailable;

fn require_sandbox() {
    assert_eq!(std::env::var("USERNAME").unwrap(), "WDAGUtilityAccount");
    assert_eq!(
        ::windows::ApplicationModel::Package::Current()
            .unwrap()
            .Id()
            .unwrap()
            .Name()
            .unwrap(),
        "Bobsans.TockPaste"
    );
}

#[test]
#[ignore = "changes startup and clipboard in a disposable MSIX sandbox"]
fn desktop_integration() {
    require_sandbox();
    assert!(crate::updates::Checker::portable().is_none());
    let initial = autostart::enabled().unwrap();
    autostart::set(!initial).unwrap();
    assert_eq!(autostart::enabled().unwrap(), !initial);
    autostart::set(initial).unwrap();
    assert_eq!(autostart::enabled().unwrap(), initial);
    println!("StartupTask round trip, initial state {initial}");

    let mut platform = Platform::new(
        &super::super::UiContext::from(&egui::Context::default()),
        &Preferences::default(),
        Locale::from_code("en"),
    );
    assert!(platform.hotkey_error().is_none());
    platform.set_hotkey("Ctrl+Alt+J").unwrap();
    platform.set_hotkey("Ctrl+Alt+Y").unwrap();
    assert!(platform.tray.as_ref().unwrap().is_visible());
    assert!(platform.set_tray_visible(false));
    assert!(platform.set_tray_visible(true));
    println!("Shortcut registration, rebinding and tray visibility passed");

    let has_text = || unsafe { IsClipboardFormatAvailable(CF_UNICODETEXT) != 0 };
    platform.copy("123456", 1).unwrap();
    assert_eq!(platform.copied.unwrap().0, unsafe {
        GetClipboardSequenceNumber()
    });
    assert!(has_text());
    std::thread::sleep(Duration::from_millis(1100));
    platform.poll();
    assert!(!has_text());

    platform.copy("123456", 15).unwrap();
    {
        let _guard = ClipboardGuard::open(platform.event_window.as_ref().unwrap().handle).unwrap();
        assert_ne!(unsafe { EmptyClipboard() }, 0);
        let text: Vec<u16> = "replacement".encode_utf16().chain([0]).collect();
        ClipboardBlock::new(&text)
            .unwrap()
            .publish(CF_UNICODETEXT)
            .unwrap();
    }
    platform.clear_copy();
    assert!(has_text());
    println!("Clipboard expiration and newer text preservation passed");
    println!(
        "Windows Hello available: {}",
        crate::system_unlock::available()
    );
}

#[test]
#[ignore = "creates or reopens synthetic data in a disposable MSIX sandbox"]
fn vault_roundtrip() {
    require_sandbox();
    let documents =
        std::path::PathBuf::from(std::env::var_os("USERPROFILE").unwrap()).join("Documents");
    let file = documents.join("TockPaste-Sandbox.tockpaste");
    let backup = documents.join("TockPaste-Backup.tockpaste");
    let locks = tempfile::tempdir().unwrap();
    let password = "Synthetic MSIX fixture only";
    if !file.exists() {
        let mut vault = Vault::create(&file, password, locks.path().into()).unwrap();
        let record = Record::from_uri(
            "otpauth://totp/Example:qa?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&digits=8",
        )
        .unwrap();
        vault.replace_records(vec![record]).unwrap();
        vault.save_backup(&backup).unwrap();
        println!("Created synthetic vault and backup");
    }
    for path in [&file, &backup] {
        let vault = Vault::open(path, password, locks.path().into()).unwrap();
        assert_eq!(vault.records().len(), 1);
        assert_eq!(&*vault.records()[0].code_at(59), "94287082");
    }
    assert!(Vault::open(&file, "incorrect", locks.path().into()).is_err());
    println!("Vault, backup, RFC 6238 vector and wrong password checks passed");
}
