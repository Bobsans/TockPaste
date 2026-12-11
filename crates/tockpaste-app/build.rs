use std::env;
use std::path::Path;

fn main() {
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        let manifest_dir =
            env::var("CARGO_MANIFEST_DIR").expect("Cargo sets the manifest directory");
        let plist = Path::new(&manifest_dir).join("Info.plist");
        println!("cargo::rerun-if-changed={}", plist.display());
        for arg in [
            "-sectcreate",
            "__TEXT",
            "__info_plist",
            plist.to_str().expect("UTF-8 plist path"),
        ] {
            println!("cargo::rustc-link-arg-bin=tockpaste=-Xlinker");
            println!("cargo::rustc-link-arg-bin=tockpaste={arg}");
        }
    }
}
