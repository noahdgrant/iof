//! The committed bindings, src/bindings.rs, match the C framing's header: bindgen run
//! again gives the same file. After a change to the header, write them again with
//!
//!     IOF_WRITE_BINDINGS=1 cargo test -p iof-serial-link --test bindings

use std::path::PathBuf;

fn generate() -> String {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let header = manifest.join("../../examples/serial/include/iof/serial_frame.h");
    bindgen::Builder::default()
        .header(header.to_str().unwrap())
        .use_core()
        .prepend_enum_name(false)
        // Sizes differ between targets; the types are what must match.
        .layout_tests(false)
        .allowlist_function("iof_frame_.*")
        .allowlist_type("iof_frame_.*")
        .allowlist_var("IOF_FRAME_.*")
        .generate()
        .expect("bindgen could not read the framing's header")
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
        "src/bindings.rs differs from the framing's header; write it again with \
         IOF_WRITE_BINDINGS=1 cargo test -p iof-serial-link --test bindings"
    );
}
