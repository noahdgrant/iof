//! IoF's release notes, the repository's `CHANGELOG.md` as of this version, split into its
//! releases so a surface shows one at a time (design/ui.md, "Release notes").
//! `CHANGELOG.md` beside this crate's manifest is a link to it, as `docs` is.

/// The whole file, as the release writes it, newest release first.
const CHANGELOG: &str = include_str!("../CHANGELOG.md");

/// The heading release-please gives the breaking changes.
const BREAKING: &str = "### ⚠ BREAKING CHANGES";

/// One release in the notes.
pub struct Release {
    /// Its version, such as `0.5.0`.
    pub version: &'static str,
    /// The day it was made, such as `2026-12-24`.
    pub date: &'static str,
    /// Its changes on GitHub, unless the notes link to none.
    pub changes: Option<&'static str>,
    /// Whether the notes list a breaking change.
    pub breaking: bool,
    body: &'static str,
}

/// Every release up to this version, newest first.
pub fn releases() -> Vec<Release> {
    split(CHANGELOG)
}

impl Release {
    /// What changed, in Markdown, without the release's heading, and without what only a
    /// developer of IoF reads: each entry's commit, the issue it closed and the requirements it
    /// answers. The link to its change request stays.
    pub fn markdown(&self) -> String {
        let lines: Vec<String> = self.body.trim().lines().map(entry).collect();
        lines.join("\n") + "\n"
    }
}

fn split(changelog: &'static str) -> Vec<Release> {
    let mut starts: Vec<usize> = changelog
        .match_indices("\n## ")
        .map(|(at, _)| at + 1)
        .collect();
    starts.push(changelog.len());
    starts
        .windows(2)
        .filter_map(|ends| release(&changelog[ends[0]..ends[1]]))
        .collect()
}

/// The release under a heading such as `## [0.5.0](<changes>) (2026-12-24)`, or with no link
/// `## 0.5.0 (2026-12-24)`.
fn release(section: &'static str) -> Option<Release> {
    let (heading, body) = section.split_once('\n')?;
    let (name, date) = heading.strip_prefix("## ")?.trim().rsplit_once(" (")?;
    let (version, changes) = match name.strip_prefix('[') {
        Some(link) => {
            let (version, url) = link.split_once("](")?;
            (version, Some(url.strip_suffix(')')?))
        }
        None => (name, None),
    };
    Some(Release {
        version,
        date: date.strip_suffix(')')?,
        changes,
        breaking: body.lines().any(|line| line == BREAKING),
        body,
    })
}

/// A line of the notes, an entry of a list without its references.
fn entry(line: &str) -> String {
    if line == BREAKING {
        return "### Breaking changes".to_owned();
    }
    if !line.starts_with("* ") {
        return line.to_owned();
    }
    let line = line.split(", closes [#").next().unwrap_or(line);
    let mut kept = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(at) = rest.find(" (") {
        kept.push_str(&rest[..at]);
        rest = &rest[at..];
        // Past the parenthesis when it is a reference, and otherwise only past its start.
        let skipped = reference(&rest[2..]).map(|length| 2 + length);
        if skipped.is_none() {
            kept.push_str(&rest[..2]);
        }
        rest = &rest[skipped.unwrap_or(2)..];
    }
    kept + rest
}

/// How long the reference `text` starts with is, its closing parenthesis included: a link to a
/// commit, or requirement IDs such as `IOF-59, IOF-158 to IOF-162`.
fn reference(text: &str) -> Option<usize> {
    if let Some(link) = text.strip_prefix('[') {
        let (label, _) = link.split_once("](")?;
        let commit = label.len() >= 7 && label.bytes().all(|byte| byte.is_ascii_hexdigit());
        return commit.then(|| text.find("))")).flatten().map(|at| at + 2);
    }
    let end = text.find(')')?;
    let ids = text[..end]
        .split(", ")
        .flat_map(|ids| ids.split(" to "))
        .all(|id| {
            id.strip_prefix("IOF-").is_some_and(|number| {
                !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())
            })
        });
    ids.then_some(end + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_heading_starts_a_release_with_its_day_changes_and_whether_it_breaks() {
        let notes = split(
            "# Changelog\n\n## [0.2.0](https://example.com/a...b) (2026-02-03)\n\n\n\
             ### ⚠ BREAKING CHANGES\n\n* gone\n\n## 0.1.0 (2026-01-02)\n\n### Features\n\n* first\n",
        );
        let read: Vec<_> = notes
            .iter()
            .map(|release| {
                (
                    release.version,
                    release.date,
                    release.changes,
                    release.breaking,
                    release.markdown(),
                )
            })
            .collect();
        assert_eq!(
            read,
            [
                (
                    "0.2.0",
                    "2026-02-03",
                    Some("https://example.com/a...b"),
                    true,
                    "### Breaking changes\n\n* gone\n".to_owned()
                ),
                (
                    "0.1.0",
                    "2026-01-02",
                    None,
                    false,
                    "### Features\n\n* first\n".to_owned()
                ),
            ]
        );
    }

    #[test]
    fn an_entry_keeps_its_change_request_and_loses_its_other_references() {
        for (written, shown) in [
            (
                "* **ui:** a page (IOF-59, IOF-158 to IOF-162) ([#7](https://e.com/7)) ([0a1b2c3](https://e.com/c)), closes [#5](https://e.com/5)",
                "* **ui:** a page ([#7](https://e.com/7))",
            ),
            (
                "* four roles (viewer, editor) and IOF-9 (see IOF-9) ([0a1b2c3](https://e.com/c))",
                "* four roles (viewer, editor) and IOF-9 (see IOF-9)",
            ),
            ("A line (IOF-1) of text", "A line (IOF-1) of text"),
        ] {
            assert_eq!(entry(written), shown);
        }
    }

    #[test]
    fn every_release_of_the_changelog_is_read_and_this_versions_is_first() {
        let headings = CHANGELOG
            .lines()
            .filter(|line| line.starts_with("## "))
            .count();
        let releases = releases();
        assert_eq!(releases.len(), headings);
        assert_eq!(releases[0].version, env!("CARGO_PKG_VERSION"));
    }
}
