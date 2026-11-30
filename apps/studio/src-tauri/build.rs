//! The `fanout` CLI is bundled as a sidecar (`bundle.externalBin` = `binaries/fanout-cli`, installed as
//! `fanout-cli` next to the Studio). tauri-build needs `binaries/fanout-cli-<target-triple>[.exe]` to exist; release builds get the real binary from
//! `scripts/build-cli.mjs` (the release workflow runs it first and sets `FANOUT_REQUIRE_SIDECAR`). For dev
//! builds and `cargo check` an empty placeholder is created, which the Studio ignores (it then looks for
//! `fanout` on PATH).

use std::path::PathBuf;

fn main() {
    let target = std::env::var("TARGET").expect("cargo sets TARGET");
    let ext = if target.contains("windows") {
        ".exe"
    } else {
        ""
    };
    let sidecar = PathBuf::from("binaries").join(format!("fanout-cli-{target}{ext}"));
    println!("cargo:rerun-if-changed={}", sidecar.display());
    println!("cargo:rerun-if-env-changed=FANOUT_REQUIRE_SIDECAR");
    let present = std::fs::metadata(&sidecar).is_ok_and(|m| m.len() > 0);
    if !present {
        if std::env::var_os("FANOUT_REQUIRE_SIDECAR").is_some() {
            panic!(
                "{} is missing – run `node apps/studio/scripts/build-cli.mjs {target}` first.",
                sidecar.display()
            );
        }
        if !sidecar.exists() {
            std::fs::create_dir_all("binaries").expect("create binaries/");
            std::fs::write(&sidecar, b"").expect("write the sidecar placeholder");
        }
        println!(
            "cargo:warning=fanout CLI not bundled ({}): the Studio falls back to `fanout` on PATH. Build it with `node apps/studio/scripts/build-cli.mjs`.",
            sidecar.display()
        );
    }
    tauri_build::build();
}
