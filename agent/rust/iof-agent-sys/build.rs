//! Builds the C agent core with the target's C compiler, under the firmware's flags and
//! settings, which it reads from the environment (design/rust-bindings.md, Building the core).
//! It writes the C flags header the core includes and the Rust constants for the same
//! flags, into OUT_DIR.

use std::env;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

/// The core's numeric settings, passed to it as macros of the same names when set. The
/// core's own `#error` stops the build when one it needs is missing.
const SETTINGS: [&str; 8] = [
    "IOF_CONTACT_LIMIT_S",
    "IOF_CONTACT_SAVE_S",
    "IOF_CONFIRM_AFTER_S",
    "IOF_CONFIRM_AFTER_BOOTS",
    "IOF_CONFIRM_SAVE_S",
    "IOF_SET_SLOT_SIZE",
    "IOF_SET_PIECE_SIZE",
    "IOF_RECEIVE_BUFFER_SIZE",
];
/// Settings that are on when set, to any value but empty.
const SWITCHES: [&str; 2] = ["IOF_CONTACT_LIMIT_NEVER", "IOF_READ_MARKS_IN_FLASH"];

struct Flag {
    id: String,
    name: String,
    restart: bool,
    /// The condition its file states, on which the agent confirms it: powered-on
    /// seconds and boots, 0 for what it does not state (design/agent.md, Confirming by
    /// condition).
    confirm: (u32, u32),
}

fn main() {
    let manifest = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    // A link to agent/core, so that the published package holds the sources. Git without
    // symlinks writes the link as a plain file, so such a checkout reads agent/core.
    let mut core = manifest.join("core");
    if !core.join("sources.cmake").exists() {
        core = manifest.join("../../core");
    }

    // docs.rs builds the documentation with no firmware, so with no flags or settings.
    // rustdoc links nothing: write a placeholder flag's constants and compile no C.
    println!("cargo:rerun-if-env-changed=DOCS_RS");
    println!("cargo:rerun-if-env-changed=IOF_FLAGS");
    println!("cargo:rerun-if-env-changed=IOF_FLAGS_DIR");
    let flags = match (setting("IOF_FLAGS_DIR"), setting("IOF_FLAGS")) {
        (Some(_), Some(_)) => fail("set only one of IOF_FLAGS_DIR and IOF_FLAGS"),
        (Some(dir), None) => {
            println!("cargo:rerun-if-changed={dir}");
            read_flag_dir(Path::new(&dir)).unwrap_or_else(|error| fail(&error))
        }
        (None, Some(list)) => parse_flags(&list).unwrap_or_else(|error| fail(&error)),
        (None, None) if env::var_os("DOCS_RS").is_some() => {
            let flags = parse_flags("example-flag:live").unwrap();
            fs::write(out.join("flags.rs"), rust_flags(&flags)).unwrap();
            return;
        }
        (None, None) => fail(
            "set IOF_FLAGS_DIR to the folder of the firmware's flag files, or IOF_FLAGS to \
             its flags, such as \"new-filter:live,new-modem:restart\" (design/rust-bindings.md)",
        ),
    };
    fs::write(out.join("iof_rust_flags.h"), c_header(&flags)).unwrap();
    // A crate that compiles more of the core, such as a transport's shared rules, gets the
    // header's folder as DEP_IOF_AGENT_FLAGS_DIR.
    println!("cargo:flags_dir={}", out.display());
    fs::write(out.join("flags.rs"), rust_flags(&flags)).unwrap();

    let mut build = cc::Build::new();
    build
        .std("c99")
        // Every enum the core passes by value is then an unsigned int, as the bindings
        // declare it, also where the compiler would make it smaller (c/check.c checks).
        .flag_if_supported("-fno-short-enums")
        .include(core.join("include"))
        .include(core.join("src"))
        .include(manifest.join("zcbor/include"))
        .include(&out)
        .define("IOF_FLAGS_HEADER", "\"iof_rust_flags.h\"")
        .define(
            "IOF_RUST_RETAINED_BYTES",
            retained_bytes(flags.len()).to_string().as_str(),
        );
    for name in SETTINGS {
        println!("cargo:rerun-if-env-changed={name}");
        if let Some(value) = setting(name) {
            build.define(name, value.as_str());
        }
    }
    for name in SWITCHES {
        println!("cargo:rerun-if-env-changed={name}");
        if setting(name).is_some() {
            build.define(name, None);
        }
    }
    for source in core_sources(&core) {
        println!("cargo:rerun-if-changed={}", source.display());
        build.file(source);
    }
    println!("cargo:rerun-if-changed={}", core.join("include").display());
    build.file(manifest.join("c/check.c"));
    // A bare-metal target has no C library; Rust's compiler builtins give the core
    // every function it uses but strnlen.
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("none") {
        build.file(manifest.join("c/libc.c"));
    }
    println!("cargo:rerun-if-changed={}", manifest.join("c").display());
    build.compile("iof_agent");

    // zcbor's decoder, which the core uses: zcbor/ holds release 0.9.3's decoder and its
    // licence, the release agent/zcbor.cmake pins (a test checks the two
    // agree). Its warnings are zcbor's, in code the core
    // does not call, so they are not shown.
    cc::Build::new()
        .std("c99")
        .warnings(false)
        .include(manifest.join("zcbor/include"))
        .file(manifest.join("zcbor/src/zcbor_common.c"))
        .file(manifest.join("zcbor/src/zcbor_decode.c"))
        .compile("zcbor");
}

/// The variable's value, or None when it is unset or empty. A firmware's
/// `.cargo/config.toml` can't unset a variable, but it can set it empty.
fn setting(name: &str) -> Option<String> {
    env::var(name).ok().filter(|value| !value.is_empty())
}

fn fail(message: &str) -> ! {
    eprintln!("iof-agent-sys: {message}");
    std::process::exit(1);
}

/// The bytes of retained memory the core needs, as `IOF_RETAINED_BYTES` gives them in
/// iof/platform.h; c/check.c fails the build should the two differ.
fn retained_bytes(flags: usize) -> usize {
    4 * (3 + flags)
}

/// The C name of a flag: its name in upper case, each character a C name can't hold
/// turned into `_` (design/agent.md).
fn flag_id(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_uppercase()
            } else {
                '_'
            }
        })
        .collect()
}

/// The identifier of a flag, which a flag set carries in place of its name: the 32-bit
/// FNV-1a hash of the name (design/protocol/decisions/2026-12-09-flag-identifiers.md).
fn identifier_of(name: &str) -> u32 {
    name.bytes().fold(0x811c9dc5, |hash, byte| {
        (hash ^ u32::from(byte)).wrapping_mul(0x01000193)
    })
}

/// The problem of two flags a set could not tell apart.
fn one_identifier(first: &str, second: &str) -> String {
    format!(
        "the flags '{first}' and '{second}' have one identifier, {:#010x}: rename one",
        identifier_of(first)
    )
}

/// The condition the flag file `file`, holding `text`, states, as
/// agent/core/iof_flags.cmake reads it: every line is blank, a `#` comment,
/// `confirm-after-seconds <n>` or `confirm-after-boots <n>`. Each line it can't take
/// goes into `problems`.
fn read_condition(file: &str, text: &str, problems: &mut Vec<String>) -> (u32, u32) {
    let (mut seconds, mut boots) = (0, 0);
    for line in text.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let stated = line.split_once([' ', '\t']).and_then(|(key, count)| {
            let count = count.trim_start();
            let digits = !count.starts_with('0') && count.bytes().all(|b| b.is_ascii_digit());
            match key {
                "confirm-after-seconds" if digits => Some(("seconds", count)),
                "confirm-after-boots" if digits => Some(("boots", count)),
                _ => None,
            }
        });
        let Some((what, count)) = stated else {
            problems.push(format!(
                "{file}: '{line}' is not 'confirm-after-seconds <n>', \
                 'confirm-after-boots <n>' with n above 0, or a # comment"
            ));
            continue;
        };
        let slot = if what == "seconds" {
            &mut seconds
        } else {
            &mut boots
        };
        match count.parse() {
            Err(_) => problems.push(format!(
                "{file}: confirm-after-{what} is more than 4294967295"
            )),
            Ok(_) if *slot != 0 => {
                problems.push(format!("{file}: confirm-after-{what} is stated twice"))
            }
            Ok(count) => *slot = count,
        }
    }
    (seconds, boots)
}

/// The flags in the folder `IOF_FLAGS_DIR` names, one file each: its name is the flag's
/// name and its extension the kind, `live` or `restart`. The list is sorted by name, as
/// agent/core/iof_flags.cmake sorts it, and every file at fault is named.
fn read_flag_dir(dir: &Path) -> Result<Vec<Flag>, String> {
    let entries = fs::read_dir(dir)
        .map_err(|error| format!("IOF_FLAGS_DIR: cannot read '{}': {error}", dir.display()))?;
    let mut files: Vec<String> = entries
        .map(|entry| entry.map(|entry| entry.file_name().to_string_lossy().into_owned()))
        .collect::<Result<_, _>>()
        .map_err(|error| format!("IOF_FLAGS_DIR: cannot read '{}': {error}", dir.display()))?;
    files.sort();
    let mut problems: Vec<String> = Vec::new();
    let mut flags: Vec<Flag> = Vec::new();
    let mut files_of: std::collections::HashMap<String, String> = Default::default();
    for file in &files {
        let (name, kind) = file.rsplit_once('.').unwrap_or((file, ""));
        let valid = name.starts_with(|c: char| c.is_ascii_alphabetic())
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
        if !valid {
            problems.push(format!(
                "{file}: '{name}' is not a valid flag name: use a letter, then letters, \
                 digits, '.', '_' and '-'"
            ));
        }
        if kind != "live" && kind != "restart" {
            problems.push(format!(
                "{file}: '{kind}' is not a kind: end the name with .live or .restart"
            ));
        }
        if !valid || (kind != "live" && kind != "restart") {
            continue;
        }
        let id = flag_id(name);
        if let Some(other) = files_of.get(&id) {
            problems.push(format!("{other} and {file} both make IOF_FLAG_{id}"));
            continue;
        }
        if let Some(other) = flags
            .iter()
            .find(|flag| identifier_of(&flag.name) == identifier_of(name))
        {
            problems.push(format!(
                "{} and {file}: {}",
                files_of[&other.id],
                one_identifier(&other.name, name)
            ));
            continue;
        }
        let path = dir.join(file);
        let confirm = if path.is_dir() {
            (0, 0)
        } else {
            let text = fs::read_to_string(&path).map_err(|error| {
                format!("IOF_FLAGS_DIR: cannot read '{}': {error}", path.display())
            })?;
            read_condition(file, &text, &mut problems)
        };
        files_of.insert(id.clone(), file.clone());
        flags.push(Flag {
            id,
            name: name.to_string(),
            restart: kind == "restart",
            confirm,
        });
    }
    if files.is_empty() {
        problems.push("the folder holds no flag file".to_string());
    }
    if !problems.is_empty() {
        return Err(format!(
            "IOF_FLAGS_DIR: flags in {}:\n  {}",
            dir.display(),
            problems.join("\n  ")
        ));
    }
    flags.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(flags)
}

/// The flags in `IOF_FLAGS`: `name:live` or `name:restart`, separated by commas.
fn parse_flags(list: &str) -> Result<Vec<Flag>, String> {
    let mut flags: Vec<Flag> = Vec::new();
    for entry in list
        .split(',')
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
    {
        let (name, kind) = entry
            .split_once(':')
            .ok_or_else(|| format!("IOF_FLAGS: '{entry}' is not name:live or name:restart"))?;
        let restart = match kind {
            "live" => false,
            "restart" => true,
            _ => {
                return Err(format!(
                    "IOF_FLAGS: '{entry}' is not name:live or name:restart"
                ));
            }
        };
        let id = flag_id(name);
        let identifier = id.starts_with(|c: char| c.is_ascii_uppercase())
            && id
                .chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
        if !identifier {
            return Err(format!(
                "IOF_FLAGS: flag '{name}' does not make an identifier ({id}); use letters, \
                 digits, '-' and '.', starting with a letter"
            ));
        }
        if flags.iter().any(|flag| flag.id == id) {
            return Err(format!("IOF_FLAGS: flag '{name}' is listed twice, as {id}"));
        }
        if let Some(other) = flags
            .iter()
            .find(|flag| identifier_of(&flag.name) == identifier_of(name))
        {
            return Err(format!("IOF_FLAGS: {}", one_identifier(&other.name, name)));
        }
        flags.push(Flag {
            id,
            name: name.to_string(),
            restart,
            confirm: (0, 0),
        });
    }
    Ok(flags)
}

fn c_header(flags: &[Flag]) -> String {
    let mut header = String::from(
        "/* Written by iof-agent-sys's build script from the firmware's flags. */\n\
         #include \"iof/flags.h\"\n\
         #define IOF_RUST_FLAGS(X) \\\n",
    );
    for flag in flags {
        let kind = if flag.restart {
            "IOF_RESTART"
        } else {
            "IOF_LIVE"
        };
        writeln!(header, "    X({}, \"{}\", {kind}) \\", flag.id, flag.name).unwrap();
    }
    header.push('\n');
    let conditions: Vec<&Flag> = flags.iter().filter(|flag| flag.confirm != (0, 0)).collect();
    if !conditions.is_empty() {
        header.push_str("#define IOF_FLAG_CONFIRMS(X) \\\n");
        for flag in conditions {
            let (seconds, boots) = flag.confirm;
            writeln!(header, "    X({}, {seconds}u, {boots}u) \\", flag.id).unwrap();
        }
        header.push('\n');
    }
    header.push_str("IOF_DEFINE_FLAGS(IOF_RUST_FLAGS)\n");
    header
}

fn rust_flags(flags: &[Flag]) -> String {
    let mut rust =
        String::from("// Written by iof-agent-sys's build script from the firmware's flags.\n");
    let mut list = String::new();
    for (index, flag) in flags.iter().enumerate() {
        writeln!(rust, "pub const IOF_FLAG_{}: iof_flag = {index};", flag.id).unwrap();
        write!(list, "{} = {index}, ", flag.id).unwrap();
    }
    writeln!(
        rust,
        "pub const IOF_FLAG_COUNT: iof_flag = {};",
        flags.len()
    )
    .unwrap();
    writeln!(
        rust,
        "/// The bytes of retained memory the core needs for these flags.\n\
         pub const RETAINED_BYTES: usize = {};",
        retained_bytes(flags.len())
    )
    .unwrap();
    writeln!(
        rust,
        "/// Calls `$callback!` with each declared flag as `ID = index`, in order.\n\
         #[macro_export]\n\
         macro_rules! for_each_flag {{\n    ($callback:ident) => {{ $callback!({list}); }};\n}}"
    )
    .unwrap();
    rust
}

/// The core's source files, as agent/core/sources.cmake lists them, the only list.
fn core_sources(core: &Path) -> Vec<PathBuf> {
    let list = core.join("sources.cmake");
    println!("cargo:rerun-if-changed={}", list.display());
    let text = fs::read_to_string(&list).unwrap();
    let sources: Vec<PathBuf> = text
        .split_whitespace()
        .filter_map(|word| word.strip_prefix("${CMAKE_CURRENT_LIST_DIR}/"))
        .map(|relative| core.join(relative))
        .collect();
    if sources.is_empty() {
        fail("agent/core/sources.cmake names no source file");
    }
    sources
}
