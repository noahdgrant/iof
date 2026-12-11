//! Builds the serial example's C framing, in the agent core, with the target's C
//! compiler, so the Rust transport and the C ones frame the link with the same code.

use std::env;
use std::path::PathBuf;

fn main() {
    let core = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("../../core");
    let source = core.join("src/serial_frame.c");
    let header = core.join("include/iof/serial_frame.h");
    println!("cargo:rerun-if-changed={}", source.display());
    println!("cargo:rerun-if-changed={}", header.display());
    cc::Build::new()
        .std("c99")
        .include(core.join("include"))
        .file(source)
        .compile("iof_serial_frame");
}
