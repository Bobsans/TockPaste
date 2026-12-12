use std::env;
use std::path::Path;

fn main() {
    let target_os = env::var("CARGO_CFG_TARGET_OS");
    if target_os.as_deref() == Ok("windows") {
        println!("cargo::rerun-if-changed=assets/tockpaste.rc");
        println!("cargo::rerun-if-changed=assets/tockpaste.ico");
        println!("cargo::rerun-if-changed=assets/tockpaste-orbit.ico");
        println!("cargo::rerun-if-changed=assets/tockpaste-layers.ico");
        println!("cargo::rerun-if-changed=assets/tockpaste-spark.ico");
        println!("cargo::rerun-if-changed=assets/tockpaste-graphite.ico");
        embed_resource::compile_for("assets/tockpaste.rc", ["tockpaste"], embed_resource::NONE)
            .manifest_required()
            .expect("failed to embed the TockPaste Windows icon");
    } else if target_os.as_deref() == Ok("macos") {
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
