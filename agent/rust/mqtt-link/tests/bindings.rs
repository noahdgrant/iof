//! The committed bindings, src/bindings.rs, match the shared rules' header: bindgen run
//! again gives the same file. After a change to the header, write them again with
//!
//!     IOF_WRITE_BINDINGS=1 cargo test -p iof-mqtt-link --test bindings

use std::path::PathBuf;

fn generate() -> String {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let include = manifest.join("../../core/include");
    bindgen::Builder::default()
        .header(include.join("iof/mqtt_link.h").to_str().unwrap())
        .clang_arg(format!("-I{}", include.display()))
        // The declarations of the link name no flag, so any header stands for them.
        .clang_arg("-DIOF_FLAGS_HEADER=<stddef.h>")
        .use_core()
        .prepend_enum_name(false)
        // Sizes differ between targets; the types are what must match.
        .layout_tests(false)
        .allowlist_function("iof_mqtt_link_.*")
        .allowlist_type("iof_mqtt_link.*")
        .allowlist_var("IOF_MQTT_LINK_.*|IOF_ERR_BUSY")
        .generate()
        .expect("bindgen could not read the link's header")
        .to_string()
}

#[test]
fn bindings_match_the_header() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/bindings.rs");
    let generated = generate();
    if std::env::var_os("IOF_WRITE_BINDINGS").is_some() {
        std::fs::write(&path, &generated).unwrap();
    }
    let committed = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        committed == generated,
        "src/bindings.rs differs from the link's header; write it again with \
         IOF_WRITE_BINDINGS=1 cargo test -p iof-mqtt-link --test bindings"
    );
}
