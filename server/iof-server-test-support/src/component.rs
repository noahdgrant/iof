//! The plugins of `server/plugins`, built for a test.

use std::path::PathBuf;
use std::sync::OnceLock;

/// Builds the plugins in `server/plugins` once, and returns the component of `name`,
/// `example` or `probe`.
pub fn component(name: &str) -> Vec<u8> {
    static BUILT: OnceLock<PathBuf> = OnceLock::new();
    let built = BUILT.get_or_init(|| {
        let target = target().join("plugins");
        // Cargo names itself to the tests it runs.
        let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        let status = std::process::Command::new(cargo)
            .args([
                "build",
                "--release",
                "--locked",
                "--target",
                "wasm32-wasip2",
            ])
            .arg("--manifest-path")
            .arg(manifest())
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

/// `server/plugins/Cargo.toml`, in the checkout the test runs in: Cargo runs a test in its
/// package's directory. The path is not compiled in, since a build cache may hand one
/// checkout the library that another one built.
fn manifest() -> PathBuf {
    let package = std::env::current_dir()
        .unwrap_or_else(|error| panic!("cannot tell where the test runs: {error}"));
    package
        .ancestors()
        .map(|directory| directory.join("plugins/Cargo.toml"))
        .find(|manifest| manifest.is_file())
        .unwrap_or_else(|| panic!("no plugins/Cargo.toml above {}", package.display()))
}

/// A folder for the tests' builds, in the target folder of the test running: its program
/// is `<target>/<profile>/deps/<test>`.
fn target() -> PathBuf {
    let program = std::env::current_exe()
        .unwrap_or_else(|error| panic!("cannot tell which test runs: {error}"));
    program
        .ancestors()
        .nth(2)
        .unwrap_or_else(|| panic!("{} is not in a target folder", program.display()))
        .join("tmp")
}
