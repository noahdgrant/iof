//! Builds the serial example's C framing with the target's C compiler, so the Rust
//! transport and the C ones frame the link with the same code.

use std::env;
use std::path::PathBuf;

fn main() {
    let serial =
        PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("../../examples/serial");
    let source = serial.join("src/serial_frame.c");
    println!("cargo:rerun-if-changed={}", source.display());
    println!(
        "cargo:rerun-if-changed={}",
        serial.join("include").display()
    );
    cc::Build::new()
        .std("c99")
        .include(serial.join("include"))
        .file(source)
        .compile("iof_serial_frame");
}
