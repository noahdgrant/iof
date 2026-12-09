//! The plugins of `server/plugins`, built for a test.

use std::path::PathBuf;
use std::sync::OnceLock;

/// Builds the plugins in `server/plugins` once, and returns the component of `name`,
/// `example` or `probe`.
pub fn component(name: &str) -> Vec<u8> {
    static BUILT: OnceLock<PathBuf> = OnceLock::new();
    let built = BUILT.get_or_init(|| {
        let target = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("plugins");
        let status = std::process::Command::new(env!("CARGO"))
            .args([
                "build",
                "--release",
                "--locked",
                "--target",
                "wasm32-wasip2",
            ])
            .arg("--manifest-path")
            .arg(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../plugins/Cargo.toml"
            ))
            .arg("--target-dir")
            .arg(&target)
            .env_remove("RUSTFLAGS")
            .env_remove("CARGO_ENCODED_RUSTFLAGS")
            .status()
            .expect("cargo runs");
        assert!(status.success(), "the test plugins do not build");
        target.join("wasm32-wasip2/release")
    });
    std::fs::read(built.join(format!("iof_plugin_{name}.wasm"))).unwrap()
}
