//! Puts the serial sample's memory.x, the same chip, where cortex-m-rt's link.x finds it,
//! the operator's public key where the firmware includes it, and stops the build when a
//! setting that has no default is unset.
use std::{env, fs, net::SocketAddrV4, path::PathBuf};

fn main() {
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    fs::copy("../serial/memory.x", out.join("memory.x")).unwrap();
    println!("cargo:rustc-link-search={}", out.display());
    println!("cargo:rerun-if-changed=../serial/memory.x");

    // No default: a key whose private half others hold would let them set the flags.
    let path = PathBuf::from(setting(
        "IOF_OPERATOR_KEY",
        "the file with your public key's 65 bytes",
    ));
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

    // No default: the broker and the topics are your fleet's.
    let broker = setting("IOF_BROKER", "your broker's IPv4 address and port");
    if broker.parse::<SocketAddrV4>().is_err() {
        fail(&format!(
            "IOF_BROKER: '{broker}' is not an IPv4 address and a port, such as 10.42.0.1:1883"
        ));
    }
    setting(
        "IOF_TOPIC_ROOT",
        "the topic levels your devices' topics are under",
    );
}

/// The variable's value; the build stops when it is unset or empty.
fn setting(name: &str, what: &str) -> String {
    println!("cargo:rerun-if-env-changed={name}");
    match env::var(name) {
        Ok(value) if !value.is_empty() => value,
        _ => fail(&format!("set {name} to {what} (README.md)")),
    }
}

fn fail(message: &str) -> ! {
    eprintln!("{message}");
    std::process::exit(1);
}
