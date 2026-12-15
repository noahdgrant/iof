//! Puts memory.x where cortex-m-rt's link.x finds it, and the operator's public key where
//! the firmware includes it.
use std::{env, fs, path::PathBuf};

fn main() {
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    fs::copy("memory.x", out.join("memory.x")).unwrap();
    println!("cargo:rustc-link-search={}", out.display());
    println!("cargo:rerun-if-changed=memory.x");

    // No default: a key whose private half others hold would let them set the flags.
    println!("cargo:rerun-if-env-changed=IOF_OPERATOR_KEY");
    let Some(path) = env::var_os("IOF_OPERATOR_KEY").filter(|path| !path.is_empty()) else {
        fail("set IOF_OPERATOR_KEY to the file with your public key's 65 bytes (README.md)");
    };
    let path = PathBuf::from(path);
    println!("cargo:rerun-if-changed={}", path.display());
    let key = fs::read(&path)
        .unwrap_or_else(|error| fail(&format!("IOF_OPERATOR_KEY: {}: {error}", path.display())));
    if key.len() != 65 || key[0] != 0x04 {
        fail(&format!(
            "IOF_OPERATOR_KEY: {} is not an uncompressed P-256 point: 65 bytes, the first 0x04",
            path.display()
        ));
    }
    fs::write(out.join("operator_key.bin"), key).unwrap();
}

fn fail(message: &str) -> ! {
    eprintln!("{message}");
    std::process::exit(1);
}
