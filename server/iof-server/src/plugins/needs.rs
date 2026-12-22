//! What a plugin says it is and needs (IOF-241): its name, the version of the plugin
//! interface it was built for, and the memory and the time one call takes, in a custom section
//! of the component named `iof:plugin-needs`, which holds JSON as [`HOW_TO`] shows. The server
//! reads it from the bytes, before it runs anything of the component. The `iof-plugin` crate writes it for a Rust
//! plugin; a plugin in another language adds the section in its build.

use serde::{Deserialize, Serialize};

/// The name of the custom section.
const SECTION: &str = "iof:plugin-needs";

/// What the version of the interface a plugin was built for starts with, to run here. The
/// version is that of iof-plugin/wit/plugin.wit, whose second number changes when a built
/// plugin would break.
const INTERFACE: &str = "0.7.";

/// How deep components and modules nest before the scan gives up.
const DEEPEST: usize = 8;

/// How to declare, for a message that says what a component lacks.
pub const HOW_TO: &str = "Declare the plugin's name, the version of the plugin interface it was \
    built for, and the memory and the time of a call, in \
    a custom section named \"iof:plugin-needs\" holding JSON such as \
    {\"name\":\"watch\",\"interface\":\"0.7.0\",\"memory_bytes\":67108864,\"call_timeout_ms\":500}, which the \
    iof-plugin crate's export! macro writes (see docs/plugins.md)";

/// The memory and time a plugin declares for one call. Both are above 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Needs {
    pub memory_bytes: u64,
    pub call_timeout_ms: u64,
}

/// What a component declares: the name it is installed under, and its needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Declaration {
    pub name: String,
    pub needs: Needs,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Section {
    name: String,
    /// Not in a plugin built for an interface before 0.3.0.
    #[serde(default)]
    interface: Option<String>,
    memory_bytes: u64,
    call_timeout_ms: u64,
}

/// What `component` declares. `Ok(None)` is a component that declares nothing, and an
/// error says why the declaration it has can't be read. One built for another version of the
/// interface is read too, so that a newer version of it can be found.
pub fn declared(component: &[u8]) -> Result<Option<Declaration>, String> {
    Ok(section(component)?.map(|section| Declaration {
        name: section.name,
        needs: Needs {
            memory_bytes: section.memory_bytes,
            call_timeout_ms: section.call_timeout_ms,
        },
    }))
}

/// Refuses a component that does not say it was built for the interface this server has. It
/// would not know the names of events and of the API's members, and a decision hook would
/// allow what it does not know.
pub fn built_for_this_server(component: &[u8]) -> Result<(), String> {
    let built_for = section(component)?.and_then(|section| section.interface);
    let version = match built_for {
        Some(version) if version.starts_with(INTERFACE) => return Ok(()),
        Some(version) => format!("version {}", super::shown(&version, 20)),
        None => "a version before 0.3.0".to_owned(),
    };
    Err(format!(
        "it was built for {version} of the plugin interface, and this server has {INTERFACE}x: \
         install a version built for that, which says so as \"interface\" in its section \
         \"{SECTION}\""
    ))
}

fn section(component: &[u8]) -> Result<Option<Section>, String> {
    let mut found = Vec::new();
    scan(component, 0, &mut found)?;
    match found.as_slice() {
        [] => Ok(None),
        [data] => {
            let section: Section = serde_json::from_slice(data).map_err(|error| {
                format!("the section \"{SECTION}\" is not read: {error}. {HOW_TO}")
            })?;
            if section.memory_bytes == 0 || section.call_timeout_ms == 0 {
                return Err(format!(
                    "the section \"{SECTION}\" declares memory_bytes and call_timeout_ms \
                     above 0"
                ));
            }
            Ok(Some(section))
        }
        _ => Err(format!("the section \"{SECTION}\" is there more than once")),
    }
}

/// A LEB128 unsigned 32-bit number at the start of `bytes`, and what follows it.
fn leb(bytes: &[u8]) -> Option<(usize, &[u8])> {
    let mut value: u64 = 0;
    for (at, byte) in bytes.iter().take(5).enumerate() {
        value |= u64::from(byte & 0x7f) << (7 * at);
        if byte & 0x80 == 0 {
            return Some((usize::try_from(value).ok()?, &bytes[at + 1..]));
        }
    }
    None
}

/// Collects the payload of each section named `iof:plugin-needs` in the module or
/// component `bytes`, and in the modules and components inside it.
fn scan<'a>(bytes: &'a [u8], depth: usize, found: &mut Vec<&'a [u8]>) -> Result<(), String> {
    let unreadable = || "it is not a WebAssembly binary that can be read".to_owned();
    if depth > DEEPEST {
        return Err(unreadable());
    }
    let mut rest = bytes
        .get(8..)
        .filter(|_| bytes.starts_with(b"\0asm"))
        .ok_or_else(unreadable)?;
    // A component's version is followed by the layer 1, and a module's by zeros.
    let component = bytes[6] == 1;
    while let Some((&id, after)) = rest.split_first() {
        let (size, after) = leb(after).ok_or_else(unreadable)?;
        let payload = after.get(..size).ok_or_else(unreadable)?;
        rest = &after[size..];
        match id {
            0 => {
                let (length, named) = leb(payload).ok_or_else(unreadable)?;
                let name = named.get(..length).ok_or_else(unreadable)?;
                if name == SECTION.as_bytes() {
                    found.push(&named[length..]);
                }
            }
            // A module or a component inside a component. In a module, these ids are the
            // type and table sections.
            1 | 4 if component => scan(payload, depth + 1, found)?,
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &[u8] = b"\0asm\x0d\0\x01\0";
    const MODULE: &[u8] = b"\0asm\x01\0\0\0";

    /// A custom section named `name` holding `data`.
    fn custom(name: &str, data: &[u8]) -> Vec<u8> {
        let mut payload = vec![u8::try_from(name.len()).unwrap()];
        payload.extend(name.as_bytes());
        payload.extend(data);
        let mut section = vec![0, u8::try_from(payload.len()).unwrap()];
        section.extend(payload);
        section
    }

    fn component(sections: &[Vec<u8>]) -> Vec<u8> {
        with(HEADER, sections)
    }

    fn with(header: &[u8], sections: &[Vec<u8>]) -> Vec<u8> {
        let mut bytes = header.to_vec();
        for section in sections {
            bytes.extend(section);
        }
        bytes
    }

    #[test]
    fn a_declaration_at_the_top_of_the_component_is_read() {
        let bytes = component(&[custom(
            SECTION,
            br#"{"name":"watch","interface":"0.7.0","memory_bytes":1048576,"call_timeout_ms":250}"#,
        )]);
        assert_eq!(
            declared(&bytes),
            Ok(Some(Declaration {
                name: "watch".to_owned(),
                needs: Needs {
                    memory_bytes: 1_048_576,
                    call_timeout_ms: 250
                }
            }))
        );
    }

    #[test]
    fn a_declaration_inside_a_core_module_is_read() {
        let inner = with(
            MODULE,
            &[custom(
                SECTION,
                br#"{"name":"inner","interface":"0.7.0","memory_bytes":7,"call_timeout_ms":9}"#,
            )],
        );
        let mut module = vec![1, u8::try_from(inner.len()).unwrap()];
        module.extend(inner);
        assert_eq!(
            declared(&component(&[module])),
            Ok(Some(Declaration {
                name: "inner".to_owned(),
                needs: Needs {
                    memory_bytes: 7,
                    call_timeout_ms: 9
                }
            }))
        );
    }

    #[test]
    fn the_type_section_of_a_module_is_not_a_module() {
        // Id 1 is a module's type section, whose payload is not a binary.
        let types = vec![1, 3, 7, 7, 7];
        let module = with(MODULE, &[types]);
        let mut section = vec![1, u8::try_from(module.len()).unwrap()];
        section.extend(module);
        assert_eq!(declared(&component(&[section])), Ok(None));
    }

    #[test]
    fn a_component_with_no_declaration_declares_none() {
        assert_eq!(declared(&component(&[custom("producers", b"x")])), Ok(None));
    }

    #[test]
    fn a_declaration_that_cannot_be_read_is_an_error() {
        for data in [
            &br#"{"name":"a","interface":"0.7.0","memory_bytes":1}"#[..],
            br#"{"interface":"0.7.0","memory_bytes":1,"call_timeout_ms":5}"#,
            br#"{"name":"a","interface":"0.7.0","memory_bytes":0,"call_timeout_ms":5}"#,
            br#"{"name":"a","interface":"0.7.0","memory_bytes":1,"call_timeout_ms":5,"extra":1}"#,
            b"not json",
        ] {
            assert!(
                declared(&component(&[custom(SECTION, data)])).is_err(),
                "{data:?}"
            );
        }
        let twice = component(&[
            custom(
                SECTION,
                br#"{"name":"a","interface":"0.7.0","memory_bytes":1,"call_timeout_ms":1}"#,
            ),
            custom(
                SECTION,
                br#"{"name":"a","interface":"0.7.0","memory_bytes":2,"call_timeout_ms":2}"#,
            ),
        ]);
        assert!(declared(&twice).unwrap_err().contains("more than once"));
        assert!(declared(b"not wasm").is_err());
    }

    #[test]
    fn a_component_runs_only_with_the_interface_it_says_it_was_built_for() {
        let built_for = |interface: &str| {
            let data = format!(r#"{{"name":"a",{interface}"memory_bytes":1,"call_timeout_ms":5}}"#);
            component(&[custom(SECTION, data.as_bytes())])
        };
        assert_eq!(
            built_for_this_server(&built_for(r#""interface":"0.7.0","#)),
            Ok(())
        );
        assert_eq!(
            built_for_this_server(&built_for(r#""interface":"0.7.7","#)),
            Ok(())
        );
        for (interface, said) in [
            ("", "a version before 0.3.0"),
            (r#""interface":"0.2.0","#, "version 0.2.0"),
            (r#""interface":"0.3.0","#, "version 0.3.0"),
            (r#""interface":"0.4.0","#, "version 0.4.0"),
            (r#""interface":"0.5.0","#, "version 0.5.0"),
            (r#""interface":"0.6.0","#, "version 0.6.0"),
            (r#""interface":"0.50.0","#, "version 0.50.0"),
        ] {
            let component = built_for(interface);
            let refused = built_for_this_server(&component).unwrap_err();
            assert!(refused.contains(said), "{refused}");
            // What it is called is still read, so its next version can be found.
            assert_eq!(declared(&component).unwrap().unwrap().name, "a");
        }
        assert!(built_for_this_server(&component(&[])).is_err());
    }
}
