//! The committed bindings, src/bindings.rs, match the core's headers: bindgen run again
//! gives the same file (design/rust-bindings.md, Bindings). After a change to a header, write
//! them again with
//!
//!     IOF_WRITE_BINDINGS=1 cargo test -p iof-agent-sys --test bindings

use std::path::PathBuf;

fn generate() -> String {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let include = manifest.join("../../core/include");
    bindgen::Builder::default()
        .header(manifest.join("c/bindgen.h").to_str().unwrap())
        .clang_args([
            format!("-I{}", include.display()),
            format!("-I{}", manifest.join("c").display()),
            "-fno-short-enums".to_string(),
        ])
        .use_core()
        .prepend_enum_name(false)
        // Sizes differ between targets, and c/check.c checks what matters on each.
        .layout_tests(false)
        .allowlist_function("iof_.*")
        .allowlist_type("iof_.*")
        .allowlist_var("IOF_.*")
        // The flags differ by firmware; src/lib.rs declares them from IOF_FLAGS.
        .blocklist_type("iof_flag")
        .blocklist_type("iof_flag_def")
        .blocklist_type("iof_kind")
        .blocklist_item("IOF_FLAG_COUNT")
        .blocklist_item("iof_flag_table")
        .blocklist_function("iof_app_restart_pending")
        .blocklist_item("IOF_FLAGS_HEADER")
        .blocklist_item("IOF_HANDLER_.*")
        .generate()
        .expect("bindgen could not read the core's headers")
        .to_string()
}

#[test]
fn bindings_match_the_headers() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/bindings.rs");
    let generated = generate();
    if std::env::var_os("IOF_WRITE_BINDINGS").is_some() {
        std::fs::write(&path, &generated).unwrap();
    }
    let committed = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        committed == generated,
        "src/bindings.rs differs from the core's headers; write it again with \
         IOF_WRITE_BINDINGS=1 cargo test -p iof-agent-sys --test bindings, then check \
         iof-agent against the change"
    );
}
