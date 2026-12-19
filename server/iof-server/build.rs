//! Embeds the built web application (`web/`, scripts/build-web.sh) from `web-dist/app`, so
//! the server serves it from its own binary (IOF-166). Without one the server builds all the
//! same, and `/` says it has no application, so work on the server needs no Node.js.
//! With `IOF_REQUIRE_UI` set, as the image and the published crate are built, a build
//! without one fails. See "Building and shipping" in design/ui.md.

use std::path::{Path, PathBuf};
use std::{env, fs, io};

fn main() -> io::Result<()> {
    println!("cargo:rerun-if-env-changed=IOF_REQUIRE_UI");
    println!("cargo:rerun-if-changed=web-dist");
    // sqlx::migrate! embeds the migrations, and a rerun-if-changed of its own leaves them out
    // of what cargo watches unless they are named.
    println!("cargo:rerun-if-changed=migrations");
    println!("cargo:rerun-if-changed=migrations-postgres");
    let application = PathBuf::from(variable("CARGO_MANIFEST_DIR")).join("web-dist/app");
    let mut files = Vec::new();
    if application.join("index.html").is_file() {
        collect(&application, "", &mut files)?;
    } else if env::var_os("IOF_REQUIRE_UI").is_some_and(|value| !value.is_empty()) {
        eprintln!(
            "IOF_REQUIRE_UI is set and {} holds no web application: build it with \
             scripts/build-web.sh",
            application.display()
        );
        std::process::exit(1);
    }
    files.sort();
    let listed: String = files
        .iter()
        .map(|(name, path)| format!("    ({name:?}, include_bytes!({path:?})),\n"))
        .collect();
    fs::write(
        Path::new(&variable("OUT_DIR")).join("web_files.rs"),
        format!("&[\n{listed}]\n"),
    )
}

fn variable(name: &str) -> std::ffi::OsString {
    env::var_os(name).expect("cargo sets it for a build script")
}

/// Each file under `directory`, as its path from the application's root and on this machine.
fn collect(directory: &Path, prefix: &str, files: &mut Vec<(String, PathBuf)>) -> io::Result<()> {
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let name = format!("{prefix}{}", entry.file_name().to_string_lossy());
        if entry.file_type()?.is_dir() {
            collect(&entry.path(), &format!("{name}/"), files)?;
        } else {
            files.push((name, entry.path()));
        }
    }
    Ok(())
}
