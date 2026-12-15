//! Builds the BLE transports' framing and contact rules, in the agent core, with the
//! target's C compiler, so the Rust transport and the C ones frame the link and count
//! contact alike.

use std::env;
use std::path::PathBuf;

fn main() {
    let core = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("../../core");
    // iof-agent-sys writes the firmware's flags header, which the core's headers include.
    let flags = env::var_os("DEP_IOF_AGENT_FLAGS_DIR")
        .expect("iof-agent-sys gives the folder of the flags header");
    let source = core.join("src/ble_link.c");
    println!("cargo:rerun-if-changed={}", source.display());
    println!("cargo:rerun-if-changed={}", core.join("include").display());
    cc::Build::new()
        .std("c99")
        .include(core.join("include"))
        .include(flags)
        .define("IOF_FLAGS_HEADER", "\"iof_rust_flags.h\"")
        .file(source)
        .compile("iof_ble_link");
}
