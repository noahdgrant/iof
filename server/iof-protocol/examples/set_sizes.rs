//! Prints the release notes' section on the size of a flag set (IOF-255): the bytes of a
//! signed set of protocol version 2 for a range of flag counts.
//!
//!     cargo run -p iof-protocol --example set_sizes

use iof_protocol::flag_set::{Flag, FlagSet, Protocol, encode, envelope, protected};

/// The flag counts the table has a row for.
const COUNTS: [usize; 7] = [0, 1, 10, 50, 100, 500, 1000];

/// The bytes of a signed set that lists `on` flags on and `disabled` flags disabled. The
/// signature's length is fixed, so zeros stand in for it.
fn size(on: usize, disabled: usize) -> usize {
    let name = |i: usize| format!("flag-{i}");
    let set = FlagSet {
        protocol: Protocol::V2,
        device_id: "0123456789abcdef".to_owned(),
        // A set number is the server's time in milliseconds.
        number: 1_764_547_200_000,
        flags: (0..on)
            .map(|i| Flag {
                name: name(i),
                limits: Vec::new(),
                retry: None,
            })
            .collect(),
        disabled: (0..disabled).map(name).collect(),
        full_report: false,
    };
    envelope(&protected(1), &encode(&set), &[0; 64]).len()
}

fn section() -> String {
    let rows: String = COUNTS
        .iter()
        .map(|&count| format!("| {count} | {} | {} |\n", size(count, 0), size(0, count)))
        .collect();
    format!(
        "## Flag set size\n\n\
         Bytes of one signed flag set, for a device ID of 16 characters, with no version \
         limits and no retries. A set carries each flag's identifier, so the length of a \
         flag's name makes no difference.\n\n\
         | Flags | All on | All disabled |\n\
         |---:|---:|---:|\n\
         {rows}"
    )
}

fn main() {
    print!("{}", section());
}

#[cfg(test)]
mod tests {
    use super::section;

    #[test]
    fn the_section_gives_the_bytes_of_a_set_for_each_flag_count() {
        let section = section();

        assert!(section.starts_with("## Flag set size\n\n"), "{section}");
        assert!(
            section.contains("| Flags | All on | All disabled |\n"),
            "{section}"
        );
        // 115 bytes empty; 7 more for each flag on and 5 for each disabled.
        assert!(section.contains("| 0 | 115 | 115 |\n"), "{section}");
        assert!(section.contains("| 1 | 122 | 120 |\n"), "{section}");
        assert!(section.contains("| 100 | 817 | 617 |\n"), "{section}");
        assert!(section.ends_with("|\n"), "{section}");
    }
}
