//! IoF's guides, `docs/*.md`, as of this version, built into `iof-server` and `iof` so each
//! surface reads the guides of the version that runs (IOF-396). `docs` beside this crate's
//! manifest is a link to the repository's `docs`, so the guides are not copied, and the
//! published crate holds them. The guides for working on IoF stay out: [`LEFT_OUT`].
//!
//! Each guide names its [`Group`] in a line under its title, `<!-- group: Firmware -->`, and
//! [`all`] lists the guides group by group.
//!
//! A guide's links are written for the repository. [`Guide::markdown`] gives them as every
//! surface starts from: a link to another guide that ships is `<name>.md`, with its
//! fragment, and any other link into the repository goes to the file on GitHub at this
//! version's tag. Each surface then rewrites the links to guides for itself with [`links`].
//! See "Guides" in design/server.md.

use std::path::{Component, Path, PathBuf};

use pulldown_cmark::{CodeBlockKind, Event, LinkType, Options, Parser, Tag, TagEnd};
use serde_json::{Value, json};

/// What a guide in the repository's `docs` is: one that ships, or one on [`LEFT_OUT`].
pub struct Guide {
    /// The file's name without `.md`, such as `zephyr`.
    pub name: &'static str,
    /// The file, with its links as written in the repository.
    pub source: &'static str,
}

/// The Markdown in `docs` that is for working on IoF, or no guide, which ships in neither `iof-server` nor
/// `iof`: a file, or a folder ending in `/`. A test fails on a guide in `docs` that neither
/// ships nor is here.
pub const LEFT_OUT: &[&str] = &["agents/", "assets/", "hardware-tests.md", "release.md"];

/// The groups the guides are listed in, in the order they are shown: each by what a reader is
/// trying to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    LearnIof,
    AddToFirmware,
    ConnectDevices,
    RunTheServer,
    OperateAFleet,
    ExtendIof,
    Migrate,
}

impl Group {
    /// Every group, in the order they are shown.
    pub const ALL: [Group; 7] = [
        Group::LearnIof,
        Group::AddToFirmware,
        Group::ConnectDevices,
        Group::RunTheServer,
        Group::OperateAFleet,
        Group::ExtendIof,
        Group::Migrate,
    ];

    /// The group's name, as a guide's group line and every surface write it.
    pub fn name(self) -> &'static str {
        match self {
            Group::LearnIof => "Learn IoF",
            Group::AddToFirmware => "Add to firmware",
            Group::ConnectDevices => "Connect devices",
            Group::RunTheServer => "Run the server",
            Group::OperateAFleet => "Operate a fleet",
            Group::ExtendIof => "Extend IoF",
            Group::Migrate => "Migrate",
        }
    }

    /// What the group's guides are for, in one line.
    pub fn about(self) -> &'static str {
        match self {
            Group::LearnIof => "What IoF does, on the pages in front of you.",
            Group::AddToFirmware => "Build the agent into a device's firmware.",
            Group::ConnectDevices => {
                "Carry IoF's messages through the device server your devices use."
            }
            Group::RunTheServer => "For system admins: install, set up and size an IoF server.",
            Group::OperateAFleet => {
                "One guide for each thing IoF has, with how to do the everyday work with it."
            }
            Group::ExtendIof => "Have IoF call code of yours.",
            Group::Migrate => "Move flags you already have into IoF.",
        }
    }

    /// Who or what the group is for, in one line, where it is a place to start: the groups a
    /// newcomer chooses among first. Migrate is reached from another tool, not chosen first.
    pub fn goal(self) -> Option<&'static str> {
        match self {
            Group::LearnIof => {
                Some("What you see here, and what a flag, a check-in and a revert are.")
            }
            Group::AddToFirmware => Some("For firmware developers putting the agent in a device."),
            Group::ConnectDevices => Some("Reach your devices through the device server they use."),
            Group::RunTheServer => Some("For system admins setting up IoF for real."),
            Group::OperateAFleet => {
                Some("Flags, devices, groups and the templates and fields that shape them.")
            }
            Group::ExtendIof | Group::Migrate => None,
        }
    }

    /// The guide to read first in the group: its first, where the group has one to start with.
    /// Migrate's guides are each for one tool, so none is first.
    pub fn start(self) -> Option<&'static Guide> {
        if self == Group::Migrate {
            return None;
        }
        GUIDES.iter().find(|guide| guide.group() == self)
    }

    /// The group named `name`, as [`Group::name`] has it.
    pub fn named(name: &str) -> Option<Group> {
        Group::ALL.into_iter().find(|group| group.name() == name)
    }
}

/// The start and end of a guide's group line.
const GROUP_LINE: (&str, &str) = ("<!-- group:", "-->");

/// Whether `line` is a group line, and the group it names if so.
fn group_line(line: &str) -> Option<&str> {
    let (start, end) = GROUP_LINE;
    Some(line.trim().strip_prefix(start)?.strip_suffix(end)?.trim())
}

/// A guide's head: the groups its group lines name, which are those among the blank lines
/// right after its title, and where its text after them starts. A line further down, such
/// as an example in a code block, is no group line.
fn head(markdown: &str) -> (Vec<&str>, usize) {
    let mut lines = markdown.split_inclusive('\n');
    let mut at = lines.next().map_or(0, str::len);
    let mut named = Vec::new();
    for line in lines {
        if let Some(name) = group_line(line) {
            named.push(name);
        } else if !line.trim().is_empty() {
            break;
        }
        at += line.len();
    }
    (named, at)
}

/// The group a guide's Markdown names in its group line, under its title, or why it names
/// none.
pub fn group(markdown: &str) -> Result<Group, String> {
    let (named, _) = head(markdown);
    let name = match named[..] {
        [] => {
            return Err(
                "the guide names no group: put `<!-- group: <group> -->` under its title"
                    .to_owned(),
            );
        }
        [name] => name,
        _ => return Err("the guide names more than one group".to_owned()),
    };
    Group::named(name).ok_or_else(|| {
        let names: Vec<&str> = Group::ALL.map(Group::name).to_vec();
        format!(
            "the guide names the group \"{name}\", which is not one of: {}",
            names.join(", ")
        )
    })
}

/// `markdown` without the group line under its title: its title, a blank line, then its
/// text. Every other line is kept as it is.
fn without_group(markdown: &str) -> String {
    let (named, at) = head(markdown);
    if named.is_empty() {
        return markdown.to_owned();
    }
    let title = markdown.split_inclusive('\n').next().unwrap_or_default();
    format!("{title}\n{}", &markdown[at..])
}

/// `markdown` without its HTML comments, such as a `<!-- guide-test: ... -->` line for the
/// test that runs a guide's commands, which are notes for those who keep the guide and are
/// shown on no surface. A comment in code, or as an example in a code block, is code and
/// stays. A blank line left doubled where a comment stood alone is taken out with it.
pub fn without_comments(markdown: &str) -> String {
    let comment = |text: &str| {
        let text = text.trim();
        text.starts_with("<!--") && text.ends_with("-->")
    };
    let mut removed: Vec<std::ops::Range<usize>> = Vec::new();
    let mut block: Option<usize> = None;
    for (event, range) in Parser::new_ext(markdown, options()).into_offset_iter() {
        match event {
            Event::Start(Tag::HtmlBlock) => block = Some(range.start),
            Event::End(TagEnd::HtmlBlock) => {
                if let Some(start) = block.take()
                    && comment(&markdown[start..range.end])
                {
                    removed.push(start..range.end);
                }
            }
            Event::InlineHtml(html) if comment(&html) => removed.push(range),
            _ => {}
        }
    }
    let mut text = markdown.to_owned();
    for mut range in removed.into_iter().rev() {
        if text[..range.start].ends_with("\n\n") && text[range.end..].starts_with('\n') {
            range.end += 1;
        }
        text.replace_range(range, "");
    }
    text
}

/// Where a guide's link to another file of the repository goes: the repository at this
/// version's tag.
const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Every guide that ships, group by group in [`Group::ALL`]'s order, each group's in the order
/// it shows them.
pub fn all() -> &'static [Guide] {
    GUIDES
}

/// IoF's release notes, the repository's `CHANGELOG.md` as of this version, newest release
/// first. `CHANGELOG.md` beside this crate's manifest is a link to it, as `docs` is.
pub const RELEASE_NOTES: &str = include_str!("../CHANGELOG.md");

/// The guide named `name`, as [`Guide::name`] has it.
pub fn find(name: &str) -> Option<&'static Guide> {
    GUIDES.iter().find(|guide| guide.name == name)
}

impl Guide {
    /// The guide's title, its first line without the `#`.
    pub fn title(&self) -> String {
        title(self.source).unwrap_or_else(|| self.name.to_owned())
    }

    /// The group the guide names. A test holds every guide that ships to naming one.
    pub fn group(&self) -> Group {
        group(self.source).unwrap_or_else(|why| panic!("docs/{}.md: {why}", self.name))
    }

    /// The guide with its links as every surface starts from (see the crate's page), and
    /// without its group line or any other comment.
    pub fn markdown(&self) -> String {
        let shown = without_comments(&without_group(self.source));
        links(&shown, |destination| {
            Some(in_repository(destination)?.unwrap_or_else(|path| {
                let path = path.to_string_lossy();
                format!("{REPOSITORY}/blob/v{VERSION}/{path}")
            }))
        })
    }
}

/// Where the relative link `destination` of a guide in `docs` goes: `Ok` with the link to a
/// guide that ships, as `<name>.md` and its fragment, or `Err` with the file's path from the
/// repository's root. `None` for a link that is not relative, or that leaves the repository.
fn in_repository(destination: &str) -> Option<Result<String, PathBuf>> {
    if destination.starts_with('#') || destination.starts_with('/') || has_scheme(destination) {
        return None;
    }
    let (path, fragment) = match destination.split_once('#') {
        Some((path, fragment)) => (path, format!("#{fragment}")),
        None => (destination, String::new()),
    };
    let mut resolved = PathBuf::from("docs");
    for part in Path::new(path).components() {
        match part {
            Component::Normal(part) => resolved.push(part),
            Component::ParentDir => {
                if !resolved.pop() {
                    return None;
                }
            }
            Component::CurDir => {}
            _ => return None,
        }
    }
    let shipped = resolved
        .strip_prefix("docs")
        .ok()
        .and_then(|rest| rest.to_str())
        .and_then(|rest| rest.strip_suffix(".md"))
        .filter(|name| find(name).is_some());
    Some(match shipped {
        Some(name) => Ok(format!("{name}.md{fragment}")),
        None => {
            resolved.as_mut_os_string().push(&fragment);
            Err(resolved)
        }
    })
}

/// Whether a link starts with a scheme, such as `https:`.
fn has_scheme(destination: &str) -> bool {
    destination.split_once(':').is_some_and(|(scheme, _)| {
        scheme.starts_with(|c: char| c.is_ascii_alphabetic())
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    })
}

/// The guide a link of [`Guide::markdown`] goes to, and its fragment with its `#`, or
/// `None` for a link to anything else.
pub fn linked_guide(destination: &str) -> Option<(&'static str, &str)> {
    let (path, fragment) = match destination.find('#') {
        Some(at) => destination.split_at(at),
        None => (destination, ""),
    };
    let guide = find(path.strip_suffix(".md")?)?;
    Some((guide.name, fragment))
}

/// `markdown` with the destination of each inline link and picture outside code replaced by
/// what `rewrite` gives for it, and kept where it gives `None`.
pub fn links(markdown: &str, mut rewrite: impl FnMut(&str) -> Option<String>) -> String {
    let mut replaced = Vec::new();
    for (event, range) in Parser::new_ext(markdown, options()).into_offset_iter() {
        let (Event::Start(Tag::Link { link_type, .. })
        | Event::Start(Tag::Image { link_type, .. })) = event
        else {
            continue;
        };
        if link_type != LinkType::Inline {
            continue;
        }
        let written = &markdown[range.clone()];
        let (Some(opened), true) = (written.rfind("]("), written.ends_with(')')) else {
            continue;
        };
        let start = range.start + opened + 2;
        let end = range.end - 1;
        let destination = markdown[start..end].trim();
        // A title after the destination is kept as it is.
        let destination = destination.split_whitespace().next().unwrap_or_default();
        let Some(new) = rewrite(destination.trim_start_matches('<').trim_end_matches('>')) else {
            continue;
        };
        let at = start + markdown[start..end].find(destination).unwrap_or_default();
        replaced.push((at..at + destination.len(), new));
    }
    let mut text = markdown.to_owned();
    for (range, new) in replaced.into_iter().rev() {
        text.replace_range(range, &new);
    }
    text
}

/// `text` with no control character but the line break and the tab, so that a guide from a
/// plugin sends no escape to a terminal or a page.
pub fn printable(text: &str) -> String {
    text.chars()
        .filter(|&c| !c.is_control() || c == '\n' || c == '\t')
        .collect()
}

/// The title of a guide: its first line, `# ` and the title, without code marks.
pub fn title(markdown: &str) -> Option<String> {
    let line = markdown.lines().next()?.strip_prefix("# ")?;
    Some(line.replace('`', "").trim().to_owned())
}

/// What a guide is about, in one line: the first sentence of its first paragraph, with links
/// as their text.
pub fn summary(markdown: &str) -> String {
    let mut paragraph = Vec::new();
    for line in markdown.lines().skip(1) {
        let line = line.trim();
        if line.is_empty() {
            if !paragraph.is_empty() {
                break;
            }
            continue;
        }
        if paragraph.is_empty()
            && !line.starts_with(|c: char| c.is_alphanumeric() || "[`*_\"".contains(c))
        {
            // A heading, a list, a table, a comment or a block: no sentence.
            continue;
        }
        paragraph.push(line);
    }
    let text = plain(&paragraph.join(" "));
    let mut end = text.len();
    for (at, _) in text.match_indices(". ") {
        let next = text[at + 2..].chars().next();
        if next.is_some_and(|c| c.is_uppercase() || "[`(".contains(c)) {
            end = at + 1;
            break;
        }
    }
    text[..end].trim().to_owned()
}

/// Markdown's text with each link as its text and no emphasis marks.
fn plain(markdown: &str) -> String {
    let mut text = String::new();
    for event in Parser::new_ext(markdown, options()) {
        match event {
            Event::Text(part) => text.push_str(&part),
            Event::Code(code) => {
                text.push('`');
                text.push_str(&code);
                text.push('`');
            }
            Event::SoftBreak | Event::HardBreak => text.push(' '),
            _ => {}
        }
    }
    text
}

/// Where a guide matches a search: its first line, from 1, and the lines from there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Excerpt {
    pub line: usize,
    pub text: String,
}

/// How many lines an excerpt shows before and after each line that matches.
const AROUND: usize = 1;

/// The words of a search: each word given, in lower case, once.
pub fn words(search: &str) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    for word in search.split_whitespace().map(str::to_lowercase) {
        if !words.contains(&word) {
            words.push(word);
        }
    }
    words
}

/// Where `markdown` matches every one of `words`, in any case, or `None` when one is not in
/// it: each line with one of them, with the lines around it. A guide with words to search
/// for and no line with any of them in its own lines matches nowhere.
pub fn search(markdown: &str, words: &[String]) -> Option<Vec<Excerpt>> {
    let lower = markdown.to_lowercase();
    if words.is_empty() || !words.iter().all(|word| lower.contains(word.as_str())) {
        return None;
    }
    let lines: Vec<&str> = markdown.lines().collect();
    let mut spans: Vec<(usize, usize)> = Vec::new();
    for (at, line) in lines.iter().enumerate() {
        let line = line.to_lowercase();
        if !words.iter().any(|word| line.contains(word.as_str())) {
            continue;
        }
        let (from, to) = (
            at.saturating_sub(AROUND),
            (at + AROUND).min(lines.len() - 1),
        );
        match spans.last_mut() {
            Some(last) if from <= last.1 + 1 => last.1 = to,
            _ => spans.push((from, to)),
        }
    }
    Some(
        spans
            .into_iter()
            .map(|(from, to)| Excerpt {
                line: from + 1,
                text: lines[from..=to].join("\n"),
            })
            .collect(),
    )
}

fn options() -> Options {
    Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS
}

/// `markdown` as a tree a page shows with elements of its own, so nothing in a guide is HTML
/// that a page renders, loads or runs: each node is `{"tag", "children"}`, with `id` on a
/// heading, `href` on a link, `start` on a numbered list and `lang` on a fenced code block's
/// `code` when the fence names its language, and a child is a node or text.
/// The tags are those of [`TAGS`]. HTML in the Markdown is its text, a picture is a link to
/// it, and a link other than those [`safe`] keeps is its text alone. Each
/// heading has an ID as GitHub makes them, so a link to a part of a guide finds it. `link`
/// gives the link for each destination with no scheme, such as a guide's.
pub fn tree(markdown: &str, link: impl Fn(&str) -> String) -> Vec<Value> {
    let mut open: Vec<Value> = vec![node("root")];
    let close = |open: &mut Vec<Value>| {
        let done = open.pop().expect("a node is open");
        push(open, done);
    };
    let mut headings: Vec<String> = Vec::new();
    for event in Parser::new_ext(markdown, options()) {
        match event {
            Event::Start(tag) => {
                let started = match tag {
                    Tag::Paragraph => node("p"),
                    Tag::Heading { level, .. } => node(&format!("h{}", level as usize)),
                    Tag::BlockQuote(_) => node("blockquote"),
                    Tag::CodeBlock(kind) => {
                        open.push(node("pre"));
                        let mut code = node("code");
                        if let Some(lang) = language(&kind) {
                            code["lang"] = json!(lang);
                        }
                        code
                    }
                    Tag::HtmlBlock => node("pre"),
                    Tag::List(Some(start)) => {
                        let mut list = node("ol");
                        list["start"] = json!(start);
                        list
                    }
                    Tag::List(None) => node("ul"),
                    Tag::Item => node("li"),
                    Tag::Table(_) => node("table"),
                    Tag::TableHead => {
                        open.push(node("thead"));
                        node("tr")
                    }
                    Tag::TableRow => node("tr"),
                    Tag::TableCell => {
                        let head = open.iter().any(|node| node["tag"] == "thead");
                        node(if head { "th" } else { "td" })
                    }
                    Tag::Emphasis => node("em"),
                    Tag::Strong => node("strong"),
                    Tag::Strikethrough => node("del"),
                    Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. } => {
                        let mut started = node("a");
                        match safe(&dest_url) {
                            Some(Safe::Outside(destination)) => {
                                started["href"] = json!(destination)
                            }
                            Some(Safe::Relative(destination)) => {
                                started["href"] = json!(link(&destination))
                            }
                            // A link that would run something is its text alone.
                            None => started = node("span"),
                        }
                        started
                    }
                    _ => node("span"),
                };
                open.push(started);
            }
            Event::End(end) => {
                if let TagEnd::Heading(_) = end {
                    let heading = open.last_mut().expect("a heading is open");
                    let slug = slug(&text_of(heading));
                    let count = headings.iter().filter(|seen| **seen == slug).count();
                    headings.push(slug.clone());
                    heading["id"] = json!(if count == 0 {
                        slug
                    } else {
                        format!("{slug}-{count}")
                    });
                }
                // A table's body is open from the end of its head to its own end.
                if end == TagEnd::Table {
                    close(&mut open);
                }
                close(&mut open);
                if matches!(end, TagEnd::CodeBlock | TagEnd::TableHead) {
                    close(&mut open);
                }
                if end == TagEnd::TableHead {
                    open.push(node("tbody"));
                }
            }
            Event::Text(text) | Event::Html(text) | Event::InlineHtml(text) => {
                push(&mut open, json!(text.as_ref()));
            }
            Event::Code(code) => {
                let mut inline = node("code");
                inline["children"] = json!([code.as_ref()]);
                push(&mut open, inline);
            }
            Event::SoftBreak => push(&mut open, json!("\n")),
            Event::HardBreak => push(&mut open, node("br")),
            Event::Rule => push(&mut open, node("hr")),
            Event::TaskListMarker(done) => {
                push(&mut open, json!(if done { "[x] " } else { "[ ] " }))
            }
            _ => {}
        }
    }
    match open.pop() {
        Some(Value::Object(mut root)) => match root.remove("children") {
            Some(Value::Array(children)) => children,
            _ => Vec::new(),
        },
        _ => Vec::new(),
    }
}

/// The language a fenced code block names, the first word of its info string, such as `rust`
/// for ` ```rust,ignore `; none for an indented block or a fence that names none.
fn language(kind: &CodeBlockKind) -> Option<String> {
    let CodeBlockKind::Fenced(info) = kind else {
        return None;
    };
    let lang = info.split([',', ' ', '\t', '{']).next().unwrap_or_default();
    (!lang.is_empty()).then(|| lang.to_owned())
}

/// A link [`tree`] keeps, as a browser reads it.
enum Safe {
    /// `http:`, `https:` or `mailto:`.
    Outside(String),
    /// A fragment, or a path with no scheme and no host.
    Relative(String),
}

/// `destination` as a browser reads it, with the C0 controls and spaces at its start and end
/// and every tab and line break taken out, when it is a link that loads or runs nothing but
/// a page: `http:`, `https:`, `mailto:`, a fragment, or a path with no `:` before its first
/// `/`, `?` or `#` that names no host. `None` for any other, such as `java\tscript:`.
fn safe(destination: &str) -> Option<Safe> {
    let cleaned: String = destination
        .trim_matches(|c: char| c <= ' ')
        .chars()
        .filter(|c| !matches!(c, '\t' | '\n' | '\r'))
        .collect();
    let lower = cleaned.to_ascii_lowercase();
    if ["http:", "https:", "mailto:"]
        .iter()
        .any(|scheme| lower.starts_with(scheme))
    {
        return Some(Safe::Outside(cleaned));
    }
    if cleaned.starts_with('#') {
        return Some(Safe::Relative(cleaned));
    }
    let path = cleaned.split(['/', '?', '#']).next().unwrap_or_default();
    // A browser reads `\` as `/`, so `/\host` names a host as `//host` does.
    let host = cleaned.starts_with('\\')
        || cleaned
            .get(..2)
            .is_some_and(|start| start.chars().all(|c| matches!(c, '/' | '\\')));
    (!path.contains(':') && !host).then_some(Safe::Relative(cleaned))
}

/// Every tag a node of [`tree`] has.
pub const TAGS: &[&str] = &[
    "p",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "blockquote",
    "pre",
    "code",
    "ol",
    "ul",
    "li",
    "table",
    "thead",
    "tbody",
    "tr",
    "th",
    "td",
    "em",
    "strong",
    "del",
    "a",
    "span",
    "br",
    "hr",
];

fn node(tag: &str) -> Value {
    json!({"tag": tag, "children": []})
}

/// Adds `child` to the node open last, joining text to the text before it.
fn push(open: &mut [Value], child: Value) {
    let children = open
        .last_mut()
        .and_then(|node| node["children"].as_array_mut())
        .expect("a node is open");
    if let (Some(Value::String(before)), Value::String(text)) = (children.last_mut(), &child) {
        before.push_str(text);
        return;
    }
    children.push(child);
}

/// The text of a node and of the nodes in it.
fn text_of(node: &Value) -> String {
    match node {
        Value::String(text) => text.clone(),
        node => node["children"]
            .as_array()
            .into_iter()
            .flatten()
            .map(text_of)
            .collect(),
    }
}

/// A heading's fragment, as GitHub makes it: lower case, with spaces as `-` and no
/// punctuation but `-` and `_`.
fn slug(text: &str) -> String {
    text.trim()
        .to_lowercase()
        .chars()
        .filter_map(|c| match c {
            ' ' => Some('-'),
            c if c.is_alphanumeric() || c == '-' || c == '_' => Some(c),
            _ => None,
        })
        .collect()
}

/// The guides that ship, group by group, each group's in the order it shows them, its start
/// first: a test fails on a guide out of its group's place. A guide added to `docs` is added here, or to
/// [`LEFT_OUT`].
static GUIDES: &[Guide] = &[
    // Learn IoF
    Guide {
        name: "tour",
        source: include_str!("../docs/tour.md"),
    },
    Guide {
        name: "demo",
        source: include_str!("../docs/demo.md"),
    },
    Guide {
        name: "quickstart",
        source: include_str!("../docs/quickstart.md"),
    },
    // Add to firmware
    Guide {
        name: "firmware",
        source: include_str!("../docs/firmware.md"),
    },
    Guide {
        name: "zephyr",
        source: include_str!("../docs/zephyr.md"),
    },
    Guide {
        name: "esp-idf",
        source: include_str!("../docs/esp-idf.md"),
    },
    Guide {
        name: "freertos",
        source: include_str!("../docs/freertos.md"),
    },
    Guide {
        name: "threadx",
        source: include_str!("../docs/threadx.md"),
    },
    Guide {
        name: "nuttx",
        source: include_str!("../docs/nuttx.md"),
    },
    Guide {
        name: "linux",
        source: include_str!("../docs/linux.md"),
    },
    Guide {
        name: "bare-metal",
        source: include_str!("../docs/bare-metal.md"),
    },
    Guide {
        name: "poor-links",
        source: include_str!("../docs/poor-links.md"),
    },
    Guide {
        name: "custom-protocol",
        source: include_str!("../docs/custom-protocol.md"),
    },
    Guide {
        name: "ci",
        source: include_str!("../docs/ci.md"),
    },
    // Connect devices
    Guide {
        name: "connect",
        source: include_str!("../docs/connect.md"),
    },
    Guide {
        name: "connector",
        source: include_str!("../docs/connector.md"),
    },
    // Run the server
    Guide {
        name: "install",
        source: include_str!("../docs/install.md"),
    },
    Guide {
        name: "import",
        source: include_str!("../docs/import.md"),
    },
    Guide {
        name: "load",
        source: include_str!("../docs/load.md"),
    },
    // Operate a fleet
    Guide {
        name: "flags",
        source: include_str!("../docs/flags.md"),
    },
    Guide {
        name: "devices",
        source: include_str!("../docs/devices.md"),
    },
    Guide {
        name: "groups",
        source: include_str!("../docs/groups.md"),
    },
    Guide {
        name: "flag-templates",
        source: include_str!("../docs/flag-templates.md"),
    },
    Guide {
        name: "flag-fields",
        source: include_str!("../docs/flag-fields.md"),
    },
    Guide {
        name: "device-fields",
        source: include_str!("../docs/device-fields.md"),
    },
    Guide {
        name: "mcp",
        source: include_str!("../docs/mcp.md"),
    },
    Guide {
        name: "task-freeze-a-flag-from-a-support-case",
        source: include_str!("../docs/task-freeze-a-flag-from-a-support-case.md"),
    },
    Guide {
        name: "task-turn-a-templates-flags-off-for-a-group",
        source: include_str!("../docs/task-turn-a-templates-flags-off-for-a-group.md"),
    },
    Guide {
        name: "task-roll-out-a-templates-flags-by-a-schedule-template",
        source: include_str!("../docs/task-roll-out-a-templates-flags-by-a-schedule-template.md"),
    },
    Guide {
        name: "task-ship-a-flag-to-testers-retry-a-revert-and-roll-it-out",
        source: include_str!(
            "../docs/task-ship-a-flag-to-testers-retry-a-revert-and-roll-it-out.md"
        ),
    },
    Guide {
        name: "task-add-a-standing-exclusion",
        source: include_str!("../docs/task-add-a-standing-exclusion.md"),
    },
    // Extend IoF
    Guide {
        name: "plugins",
        source: include_str!("../docs/plugins.md"),
    },
    Guide {
        name: "decision-hooks",
        source: include_str!("../docs/decision-hooks.md"),
    },
    Guide {
        name: "webhooks",
        source: include_str!("../docs/webhooks.md"),
    },
    // Migrate
    Guide {
        name: "migrate-from-aws-iot-shadow",
        source: include_str!("../docs/migrate-from-aws-iot-shadow.md"),
    },
    Guide {
        name: "migrate-from-azure-twin",
        source: include_str!("../docs/migrate-from-azure-twin.md"),
    },
    Guide {
        name: "migrate-from-balena",
        source: include_str!("../docs/migrate-from-balena.md"),
    },
    Guide {
        name: "migrate-from-configcat",
        source: include_str!("../docs/migrate-from-configcat.md"),
    },
    Guide {
        name: "migrate-from-firebase-remote-config",
        source: include_str!("../docs/migrate-from-firebase-remote-config.md"),
    },
    Guide {
        name: "migrate-from-flagd",
        source: include_str!("../docs/migrate-from-flagd.md"),
    },
    Guide {
        name: "migrate-from-flagsmith",
        source: include_str!("../docs/migrate-from-flagsmith.md"),
    },
    Guide {
        name: "migrate-from-golioth",
        source: include_str!("../docs/migrate-from-golioth.md"),
    },
    Guide {
        name: "migrate-from-growthbook",
        source: include_str!("../docs/migrate-from-growthbook.md"),
    },
    Guide {
        name: "migrate-from-launchdarkly",
        source: include_str!("../docs/migrate-from-launchdarkly.md"),
    },
    Guide {
        name: "migrate-from-particle",
        source: include_str!("../docs/migrate-from-particle.md"),
    },
    Guide {
        name: "migrate-from-unleash",
        source: include_str!("../docs/migrate-from-unleash.md"),
    },
    Guide {
        name: "migrate-from-generic",
        source: include_str!("../docs/migrate-from-generic.md"),
    },
];
