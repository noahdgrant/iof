//! IoF's guides and release notes as of this version, and the guides of the plugins a project
//! is granted (IOF-396 to IOF-399). IoF's guides and release notes say nothing of a project, so
//! they are read with no key; a plugin's guide is read in a project it is granted, with a key.
//! See "Guides" in `design/server.md`.

use std::sync::LazyLock;

use iof_guides::Group;

use super::*;

/// The most words and bytes a search holds: a limit on the request, so that a search with
/// no key costs little.
const MOST_WORDS: usize = 32;
const MOST_BYTES: usize = 1024;

/// IoF's guides, group by group, with their Markdown as every surface reads it, made once.
static GUIDES: LazyLock<Vec<Ours>> = LazyLock::new(|| {
    iof_guides::all()
        .iter()
        .map(|guide| Ours {
            name: guide.name,
            group: guide.group(),
            markdown: guide.markdown(),
        })
        .collect()
});

/// One of IoF's guides as the API gives it.
struct Ours {
    name: &'static str,
    group: Group,
    markdown: String,
}

/// Whose a guide is: IoF's, in a group, or a plugin's.
#[derive(Clone, Copy)]
enum Whose<'a> {
    Ours(Group),
    Plugin(&'a str),
}

pub(super) fn routes() -> Router<Api> {
    Router::new()
        .route("/v1/guides", get(list_guides))
        .route("/v1/guides/{name}", get(read_guide))
        .route("/v1/plugin-guides/{plugin}", get(read_plugin_guide))
        .route("/v1/release-notes", get(read_release_notes))
}

/// Whether the operator API answers `path` with no key: IoF's own guides and release notes.
pub(super) fn open(path: &str) -> bool {
    path == "/v1/guides" || path.starts_with("/v1/guides/") || path == "/v1/release-notes"
}

/// One guide as a list shows it.
fn listed(name: &str, whose: Whose, markdown: &str) -> Value {
    let (group, plugin) = match whose {
        Whose::Ours(group) => (Some(group.name()), None),
        Whose::Plugin(plugin) => (None, Some(plugin)),
    };
    json!({
        "name": name,
        "title": iof_guides::title(markdown).unwrap_or_else(|| name.to_owned()),
        "summary": iof_guides::summary(markdown),
        "group": group,
        "plugin": plugin,
    })
}

/// The groups IoF's guides are in, in the order every surface shows them.
fn groups() -> Value {
    Group::ALL
        .into_iter()
        .map(|group| {
            json!({
                "name": group.name(),
                "summary": group.about(),
                "goal": group.goal(),
                "start": group.start().map(|guide| guide.name),
            })
        })
        .collect()
}

/// One guide to read: as listed, with its Markdown and that as a tree for a page to show, in
/// which a link to another guide goes to its page in the web UI.
fn read(name: &str, whose: Whose, markdown: String) -> Value {
    let mut guide = listed(name, whose, &markdown);
    guide["content"] = content(&markdown);
    guide["markdown"] = json!(markdown);
    guide
}

/// The tree of `markdown` for a page to show, in which a link to another guide goes to its
/// page in the web UI.
fn content(markdown: &str) -> Value {
    json!(iof_guides::tree(markdown, |destination| {
        match iof_guides::linked_guide(destination) {
            Some((guide, fragment)) => format!("/docs/{guide}{fragment}"),
            None => destination.to_owned(),
        }
    }))
}

/// The guides of the plugins the caller sees: those granted the caller's project, or for an
/// system admin those of every installed plugin, each without its comments, as IoF's are.
async fn plugin_guides(api: &Api, caller: &Caller) -> Result<Vec<(String, String)>, Error> {
    let mut connection = api.pool.acquire().await?;
    let project = (!caller.system_admin).then_some(caller.project.as_str());
    let guides = crate::plugins::guides(&mut connection, project)
        .await
        .map_err(|error| Error::Internal(error.to_string()))?;
    Ok(guides
        .into_iter()
        .map(|(plugin, markdown)| (plugin, iof_guides::without_comments(&markdown)))
        .collect())
}

#[derive(Deserialize)]
struct Search {
    q: Option<String>,
}

/// `GET /v1/guides`: IoF's guides, group by group, and, with a key, the guides of the
/// project's plugins, with the groups in order. With `q`, only those that hold every word of
/// it, each with the lines it matches on.
async fn list_guides(
    State(api): State<Api>,
    caller: Option<Extension<Caller>>,
    search: Result<Query<Search>, QueryRejection>,
) -> Answer {
    let Query(search) = search.map_err(|rejection| Error::BadRequest(rejection.body_text()))?;
    let q = search.q.as_deref().unwrap_or_default();
    let too_long = || {
        Err(Error::BadRequest(format!(
            "a search holds at most {MOST_WORDS} words and {MOST_BYTES} bytes"
        )))
    };
    // The size is checked before the words are split out, so a long search costs nothing.
    if q.len() > MOST_BYTES {
        return too_long();
    }
    let words = iof_guides::words(q);
    if words.len() > MOST_WORDS {
        return too_long();
    }
    let mut found = Vec::new();
    let mut add = |name: &str, whose: Whose, markdown: &str| {
        let mut guide = listed(name, whose, markdown);
        if search.q.is_some() {
            let Some(matches) = iof_guides::search(markdown, &words) else {
                return;
            };
            guide["matches"] = matches
                .into_iter()
                .map(|excerpt| json!({"line": excerpt.line, "text": excerpt.text}))
                .collect();
        }
        found.push(guide);
    };
    for guide in GUIDES.iter() {
        add(guide.name, Whose::Ours(guide.group), &guide.markdown);
    }
    if let Some(Extension(caller)) = &caller {
        for (plugin, markdown) in plugin_guides(&api, caller).await? {
            add(&plugin, Whose::Plugin(&plugin), &markdown);
        }
    }
    Ok(Json(json!({ "guides": found, "groups": groups() })).into_response())
}

/// `GET /v1/guides/{name}`: one of IoF's guides.
async fn read_guide(name: Result<Path<String>, PathRejection>) -> Answer {
    let Path(name) = name?;
    let guide = GUIDES
        .iter()
        .find(|guide| guide.name == name)
        .ok_or_else(|| Error::NotFound(format!("no guide is named \"{name}\"")))?;
    Ok(Json(read(
        guide.name,
        Whose::Ours(guide.group),
        guide.markdown.clone(),
    ))
    .into_response())
}

/// `GET /v1/plugin-guides/{plugin}`: the guide of a plugin the caller's project is granted,
/// or for a system admin of any installed plugin.
async fn read_plugin_guide(
    State(api): State<Api>,
    caller: Option<Extension<Caller>>,
    plugin: Result<Path<String>, PathRejection>,
) -> Answer {
    let Path(plugin) = plugin?;
    let Some(Extension(caller)) = caller else {
        return Err(Error::Unauthorized(
            "a plugin's guide is read with a key, in a project the plugin is granted".to_owned(),
        ));
    };
    let markdown = plugin_guides(&api, &caller)
        .await?
        .into_iter()
        .find_map(|(name, markdown)| (name == plugin).then_some(markdown))
        .ok_or_else(|| {
            Error::NotFound(format!(
                "no plugin granted this project is named \"{plugin}\" and has a guide"
            ))
        })?;
    Ok(Json(read(&plugin, Whose::Plugin(&plugin), markdown)).into_response())
}

/// `GET /v1/release-notes`: IoF's release notes, as of the version that runs, newest release
/// first.
async fn read_release_notes() -> Answer {
    let markdown = iof_guides::RELEASE_NOTES;
    Ok(Json(json!({
        "version": env!("CARGO_PKG_VERSION"),
        "markdown": markdown,
        "content": content(markdown),
    }))
    .into_response())
}
