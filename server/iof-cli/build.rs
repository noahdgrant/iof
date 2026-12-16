//! Finds the sources of `iof convert`: each folder of `src/convert/sources/` with a
//! `mod.rs` is one, named by the folder with each `_` as `-`. It writes their module declarations and the list
//! of them, so a unit that adds a source adds a folder and edits no list. See "What a source
//! is" in design/converters.md.

use std::path::PathBuf;
use std::{env, fs, io};

fn main() -> io::Result<()> {
    let manifest = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets it"));
    let folder = manifest.join("src/convert/sources");
    println!("cargo:rerun-if-changed={}", folder.display());
    let mut names = Vec::new();
    for entry in fs::read_dir(&folder)? {
        let path = entry?.path();
        if path.join("mod.rs").is_file() {
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .expect("a source's folder is named in UTF-8")
                .to_owned();
            let valid = name.starts_with(|c: char| c.is_ascii_lowercase())
                && name
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
            if !valid {
                eprintln!(
                    "{}: a source's folder is named in lower-case letters, digits and _",
                    path.display()
                );
                std::process::exit(1);
            }
            names.push((name, path.join("mod.rs")));
        }
    }
    names.sort();
    let mut text = String::new();
    for (name, path) in &names {
        let path = path.to_str().expect("the path is UTF-8");
        text.push_str(&format!("#[path = {path:?}]\nmod {name};\n"));
    }
    text.push_str(
        "/// Every source, sorted by name.\npub(super) static ALL: &[&dyn super::Source] = &[\n",
    );
    for (name, _) in &names {
        text.push_str(&format!("    {name}::SOURCE,\n"));
    }
    text.push_str("];\n/// The folder of each source in ALL.\n#[cfg(test)]\npub(super) static FOLDERS: &[&str] = &[\n");
    for (name, _) in &names {
        text.push_str(&format!("    {name:?},\n"));
    }
    text.push_str("];\n");
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("cargo sets it"));
    fs::write(out.join("sources.rs"), text)
}
