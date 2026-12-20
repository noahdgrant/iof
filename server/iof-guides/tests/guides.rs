//! The guides that ship, their links and how they are searched and shown (IOF-396 to
//! IOF-398).

use std::path::Path;

/// Each Markdown file under `docs`, by its path from there.
fn written(folder: &Path, prefix: &str, found: &mut Vec<String>) {
    for entry in std::fs::read_dir(folder).unwrap() {
        let entry = entry.unwrap();
        let name = format!("{prefix}{}", entry.file_name().to_string_lossy());
        if entry.file_type().unwrap().is_dir() {
            written(&entry.path(), &format!("{name}/"), found);
        } else if name.ends_with(".md") {
            found.push(name);
        }
    }
}

#[test]
fn every_guide_in_docs_ships_or_is_left_out() {
    let docs = Path::new(env!("CARGO_MANIFEST_DIR")).join("docs");
    let mut found = Vec::new();
    written(&docs, "", &mut found);
    let shipped: Vec<String> = iof_guides::all()
        .iter()
        .map(|guide| format!("{}.md", guide.name))
        .collect();
    for file in &found {
        let left_out = iof_guides::LEFT_OUT
            .iter()
            .any(|left| file == left || (left.ends_with('/') && file.starts_with(left)));
        assert!(
            shipped.contains(file) != left_out,
            "docs/{file} must either ship, in iof-guides' list, or be on its LEFT_OUT, and not both"
        );
    }
    for file in &shipped {
        assert!(found.contains(file), "{file} ships and is not in docs");
    }
    assert!(
        found.len() > shipped.len(),
        "the guides for working on IoF stay out"
    );
}

#[test]
fn the_platform_and_migration_guides_ship_and_the_release_guide_does_not() {
    for name in [
        "zephyr",
        "esp-idf",
        "freertos",
        "migrate-from-flagd",
        "install",
    ] {
        assert!(iof_guides::find(name).is_some(), "{name}");
    }
    assert!(iof_guides::find("release").is_none());
    assert!(iof_guides::find("how-to-run").is_none());
    assert!(iof_guides::find("hardware-tests").is_none());
}

#[test]
fn each_guide_names_its_group_and_the_guides_come_in_group_order() {
    use iof_guides::Group;
    let names = |group: Group| -> Vec<&str> {
        iof_guides::all()
            .iter()
            .filter(|guide| guide.group() == group)
            .map(|guide| guide.name)
            .collect()
    };
    assert_eq!(
        Group::ALL.map(Group::name),
        [
            "Learn IoF",
            "Operate a fleet",
            "Run the server",
            "Add to firmware",
            "Connect devices",
            "Extend IoF",
            "Migrate",
        ]
    );
    let starts = Group::ALL.map(|group| group.start().map(|guide| guide.name));
    assert_eq!(
        starts,
        [
            Some("tour"),
            Some("flags"),
            Some("install"),
            Some("firmware"),
            Some("connect"),
            Some("plugins"),
            None,
        ]
    );
    for group in Group::ALL {
        if let Some(start) = group.start() {
            assert_eq!(names(group).first(), Some(&start.name), "{group:?}");
        }
    }
    let goals: Vec<Group> = Group::ALL
        .into_iter()
        .filter(|group| group.goal().is_some())
        .collect();
    assert_eq!(
        goals,
        [
            Group::LearnIof,
            Group::OperateAFleet,
            Group::RunTheServer,
            Group::AddToFirmware,
            Group::ConnectDevices,
        ]
    );
    assert_eq!(names(Group::LearnIof), ["tour", "demo", "quickstart"]);
    assert_eq!(names(Group::ConnectDevices), ["connect", "connector"]);
    assert_eq!(names(Group::RunTheServer), ["install", "import", "load"]);
    assert_eq!(
        names(Group::ExtendIof),
        ["plugins", "decision-hooks", "webhooks", "lookup"]
    );
    assert_eq!(
        names(Group::OperateAFleet),
        [
            "flags",
            "devices",
            "groups",
            "flag-templates",
            "flag-fields",
            "device-fields",
            "mcp",
        ]
    );
    let migrations = names(Group::Migrate);
    assert_eq!(migrations.len(), 13, "{migrations:?}");
    assert!(
        migrations
            .iter()
            .all(|name| name.starts_with("migrate-from-")),
        "{migrations:?}"
    );
    assert_eq!(migrations.last(), Some(&"migrate-from-generic"));
    assert_eq!(
        names(Group::AddToFirmware),
        [
            "firmware",
            "zephyr",
            "esp-idf",
            "freertos",
            "threadx",
            "nuttx",
            "linux",
            "bare-metal",
            "poor-links",
            "custom-protocol",
            "ci",
        ]
    );
    let groups: Vec<Group> = iof_guides::all()
        .iter()
        .map(|guide| guide.group())
        .collect();
    assert!(
        groups.is_sorted(),
        "the guides are listed group by group: {groups:?}"
    );
    for group in Group::ALL {
        assert!(!group.about().is_empty(), "{group:?}");
        assert_eq!(Group::named(group.name()), Some(group));
    }
}

#[test]
fn a_guide_with_no_group_an_unknown_one_or_two_is_refused() {
    use iof_guides::Group;
    assert_eq!(
        iof_guides::group("# A guide\n\n<!-- group: Add to firmware -->\n\nText.\n"),
        Ok(Group::AddToFirmware)
    );
    for (written, why) in [
        ("# A guide\n\nText.\n", "names no group"),
        (
            "# A guide\n\n<!-- group: Elsewhere -->\n\nText.\n",
            "Elsewhere",
        ),
        (
            "# A guide\n\n<!-- group: Add to firmware -->\n<!-- group: Migrate -->\n\nText.\n",
            "more than one",
        ),
    ] {
        let refused = iof_guides::group(written).unwrap_err();
        assert!(refused.contains(why), "{refused}");
    }
}

#[test]
fn only_the_group_line_under_the_title_is_read_and_left_out() {
    use iof_guides::Group;
    let source = "# A guide\n\n<!-- group: Add to firmware -->\n\nText.\n\n```markdown\n# Yours\n\n\
                  <!-- group: Migrate -->\n```\n";
    assert_eq!(iof_guides::group(source), Ok(Group::AddToFirmware));
    let guide = iof_guides::Guide {
        name: "a-guide",
        source,
    };
    assert_eq!(
        guide.markdown(),
        "# A guide\n\nText.\n\n```markdown\n# Yours\n\n<!-- group: Migrate -->\n```\n"
    );
    let below = "# A guide\n\nText.\n\n<!-- group: Add to firmware -->\n";
    assert!(iof_guides::group(below).is_err());
    let guide = iof_guides::Guide {
        name: "a-guide",
        source: below,
    };
    // It names no group, and like any other comment is shown nowhere.
    assert_eq!(guide.markdown(), "# A guide\n\nText.\n\n");
}

#[test]
fn the_group_line_is_not_in_what_a_surface_shows() {
    for guide in iof_guides::all() {
        let markdown = guide.markdown();
        assert!(!markdown.contains("<!-- group:"), "{}", guide.name);
        assert!(markdown.starts_with("# "), "{}", guide.name);
        let lines: Vec<&str> = markdown.lines().take(3).collect();
        assert!(
            lines[1].is_empty() && !lines[2].is_empty(),
            "{}: {lines:?}",
            guide.name
        );
    }
}

#[test]
fn a_link_to_a_guide_names_it_and_any_other_goes_to_the_file_at_this_version() {
    let guide = iof_guides::find("esp-idf").unwrap();
    let markdown = guide.markdown();
    assert!(markdown.contains("](firmware.md)"), "{markdown}");
    let version = env!("CARGO_PKG_VERSION");
    let repository = format!("https://github.com/noahdgrant/iof/blob/v{version}/");
    assert!(
        markdown.contains(&format!("]({repository}samples/")),
        "{markdown}"
    );
    assert!(!markdown.contains("](../"), "{markdown}");

    let written = "See [the design](../design/ui.md#import-and-export), [import](import.md#the-file), \
                   [this](#below), [MQTT](https://mqtt.org) and `[code](../x.md)`.\n";
    let rewritten = iof_guides::links(written, |destination| Some(format!("<{destination}>")));
    assert_eq!(
        rewritten,
        "See [the design](<../design/ui.md#import-and-export>), [import](<import.md#the-file>), \
         [this](<#below>), [MQTT](<https://mqtt.org>) and `[code](../x.md)`.\n"
    );
    assert_eq!(
        iof_guides::linked_guide("import.md#the-file"),
        Some(("import", "#the-file"))
    );
    assert_eq!(iof_guides::linked_guide("release.md"), None);
    assert_eq!(
        iof_guides::linked_guide("https://example.com/import.md"),
        None
    );
}

#[test]
fn a_search_finds_a_guide_by_words_in_its_body_with_the_lines_around() {
    let words = iof_guides::words("NVS_FLASH  sdkconfig");
    let found: Vec<&str> = iof_guides::all()
        .iter()
        .filter(|guide| iof_guides::search(guide.source, &words).is_some())
        .map(|guide| guide.name)
        .collect();
    assert_eq!(found, ["esp-idf"]);

    let text = "# T\n\none\nthe flag set\nthree\nfour\nfive\nsix flag\n";
    let excerpts = iof_guides::search(text, &iof_guides::words("FLAG")).unwrap();
    assert_eq!(
        excerpts,
        [
            iof_guides::Excerpt {
                line: 3,
                text: "one\nthe flag set\nthree".to_owned()
            },
            iof_guides::Excerpt {
                line: 7,
                text: "five\nsix flag".to_owned()
            },
        ]
    );
    assert_eq!(
        iof_guides::search(text, &iof_guides::words("flag zebra")),
        None
    );
    assert_eq!(iof_guides::search(text, &[]), None);
}

#[test]
fn a_guide_has_a_title_and_a_line_on_what_it_is() {
    let guide = iof_guides::find("connector").unwrap();
    assert_eq!(guide.title(), "Write a connector");
    let summary = iof_guides::summary(guide.source);
    assert!(
        summary.starts_with("Carry the flag set from IoF"),
        "{summary}"
    );
    assert!(
        summary.ends_with('.') && !summary.contains(". "),
        "{summary}"
    );
    for guide in iof_guides::all() {
        assert!(
            !iof_guides::summary(guide.source).is_empty(),
            "{}",
            guide.name
        );
        assert!(iof_guides::title(guide.source).is_some(), "{}", guide.name);
    }
}

#[test]
fn each_guide_s_line_says_what_it_does_and_not_whom_it_is_for() {
    let mut wrong = Vec::new();
    for guide in iof_guides::all() {
        let summary = iof_guides::summary(guide.source);
        if summary.is_empty()
            || summary.starts_with("This guide")
            || summary.starts_with("This page")
        {
            wrong.push(format!("{}: {summary:?}", guide.name));
        }
    }
    assert!(
        wrong.is_empty(),
        "each guide's first sentence is its line under the title, and says what it does:\n{}",
        wrong.join("\n")
    );
}

#[test]
fn a_guide_is_shown_as_a_tree_that_loads_nothing_and_runs_nothing() {
    let markdown = "# A guide\n\n## 1. Set it up\n\n<script>alert(1)</script>\n\n\
                    ![a picture](https://example.com/p.png) [run](javascript:alert(1)) \
                    [other](other.md#x) [web](https://example.com) <b>bold</b> `code`\n\n\
                    ## 1. Set it up\n\n| a | b |\n|---|---|\n| 1 | 2 |\n";
    let tree = iof_guides::tree(markdown, |destination| format!("/docs/{destination}"));
    let text = serde_json::to_string(&tree).unwrap();
    assert_eq!(
        tree[0],
        serde_json::json!({"tag": "h1", "id": "a-guide", "children": ["A guide"]})
    );
    assert_eq!(tree[1]["id"], "1-set-it-up");
    assert_eq!(
        tree[2],
        serde_json::json!({"tag": "pre", "children": ["<script>alert(1)</script>\n"]})
    );
    let paragraph = &tree[3]["children"];
    assert_eq!(
        paragraph[0],
        serde_json::json!({"tag": "a", "href": "https://example.com/p.png", "children": ["a picture"]})
    );
    assert_eq!(
        paragraph[2],
        serde_json::json!({"tag": "span", "children": ["run"]})
    );
    assert!(!text.contains("javascript"), "{text}");
    assert!(
        text.contains(r#"{"children":["other"],"href":"/docs/other.md#x","tag":"a"}"#),
        "{text}"
    );
    assert!(text.contains("<b>bold</b>"), "{text}");
    assert!(
        text.contains(r#"{"children":["code"],"tag":"code"}"#),
        "{text}"
    );
    assert_eq!(tree[4]["id"], "1-set-it-up-1");
    assert_eq!(tree[5]["children"][0]["tag"], "thead");
    assert_eq!(
        tree[5]["children"][0]["children"][0]["children"][0]["tag"],
        "th"
    );
    assert_eq!(tree[5]["children"][1]["tag"], "tbody");
    assert_eq!(
        tree[5]["children"][1]["children"][0]["children"][1]["tag"],
        "td"
    );
    let mut tags = Vec::new();
    collect(&serde_json::Value::Array(tree), &mut tags);
    for tag in tags {
        assert!(iof_guides::TAGS.contains(&tag.as_str()), "{tag}");
    }
}

#[test]
fn a_link_a_browser_would_run_after_its_own_clean_up_is_its_text_alone() {
    for written in [
        "[a](java&#9;script:alert(1))",
        "[a](&#32;javascript:alert(1))",
        "[a](&#32;data:text/html,<b>x</b>)",
        "[a](JaVa&#10;Script:alert(1))",
        "[a](&#1;javascript:alert(1))",
        "[a](vbscript:x)",
        "[a](//example.com/p)",
        "[a](/&#92;example.com/p)",
        "[a](x:y/z)",
    ] {
        let tree = iof_guides::tree(written, |destination| destination.to_owned());
        assert_eq!(
            tree[0]["children"][0],
            serde_json::json!({"tag": "span", "children": ["a"]}),
            "{written}"
        );
    }
    for (written, href) in [
        ("[a](HTTPS://example.com)", "HTTPS://example.com"),
        ("[a](&#32;https://exa&#9;mple.com)", "https://example.com"),
        ("[a](mailto:x@example.com)", "mailto:x@example.com"),
        ("[a](#below)", "#below"),
        ("[a](other.md#x)", "other.md#x"),
        ("[a](../a/b.md?x=y:z)", "../a/b.md?x=y:z"),
        ("[a](a/b:c)", "a/b:c"),
    ] {
        let tree = iof_guides::tree(written, |destination| destination.to_owned());
        assert_eq!(
            tree[0]["children"][0],
            serde_json::json!({"tag": "a", "href": href, "children": ["a"]}),
            "{written}"
        );
    }
}

#[test]
fn a_code_block_keeps_its_language_and_one_without_has_none() {
    let markdown = "```rust\nfn main() {}\n```\n\n```rust,ignore\nlet a = 1;\n```\n\n\
                    ```\nplain\n```\n\n    indented\n";
    let tree = iof_guides::tree(markdown, |destination| destination.to_owned());
    assert_eq!(
        tree[0],
        serde_json::json!({"tag": "pre", "children": [
            {"tag": "code", "lang": "rust", "children": ["fn main() {}\n"]}
        ]})
    );
    assert_eq!(tree[1]["children"][0]["lang"], "rust");
    assert!(tree[2]["children"][0].get("lang").is_none(), "{}", tree[2]);
    assert!(tree[3]["children"][0].get("lang").is_none(), "{}", tree[3]);
}

#[test]
fn a_comment_in_a_guide_is_shown_nowhere_but_one_in_code_is_code() {
    let markdown = "# A guide\n\nRun it.\n\n<!-- guide-test: then expect \"hello\" -->\n```sh\nrun\n```\n\n\
                    <!-- a note\non two lines -->\n\nText <!-- inline --> here, `<!-- code -->`.\n\n\
                    ```html\n<!-- an example -->\n```\n";
    assert_eq!(
        iof_guides::without_comments(markdown),
        "# A guide\n\nRun it.\n\n```sh\nrun\n```\n\nText  here, `<!-- code -->`.\n\n\
         ```html\n<!-- an example -->\n```\n"
    );
    for guide in iof_guides::all() {
        let shown = guide.markdown();
        let tree = serde_json::to_string(&iof_guides::tree(&shown, |d| d.to_owned())).unwrap();
        assert!(!shown.contains("guide-test:"), "{}", guide.name);
        assert!(!tree.contains("guide-test:"), "{}", guide.name);
    }
}

#[test]
fn printable_text_has_no_control_character_but_the_line_break_and_the_tab() {
    assert_eq!(
        iof_guides::printable("a\x1b]52;c;eA==\x07\tb\r\n\u{9b}c"),
        "a]52;c;eA==\tb\nc"
    );
}

#[test]
fn a_search_looks_for_each_word_once() {
    assert_eq!(iof_guides::words("the The  flag the"), ["the", "flag"]);
}

fn collect(value: &serde_json::Value, tags: &mut Vec<String>) {
    match value {
        serde_json::Value::Array(items) => items.iter().for_each(|item| collect(item, tags)),
        serde_json::Value::Object(node) => {
            tags.push(node["tag"].as_str().unwrap().to_owned());
            collect(&node["children"], tags);
        }
        _ => {}
    }
}

#[test]
fn the_release_notes_start_with_this_versions_release() {
    let first = iof_guides::RELEASE_NOTES
        .lines()
        .find(|line| line.starts_with("## "))
        .expect("the release notes name a release");
    let version = env!("CARGO_PKG_VERSION");
    assert!(
        first.starts_with(&format!("## [{version}]")),
        "the first release is not {version}: {first}"
    );
}
