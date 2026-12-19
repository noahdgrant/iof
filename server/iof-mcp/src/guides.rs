//! IoF's guides and the project's plugins' guides as MCP resources (IOF-398), read through
//! the operator API's guide routes, so an agent reads the guides of the server's version.
//! One of IoF's is `iof://guides/<name>` and a plugin's `iof://plugin-guides/<plugin>`, and a
//! link from one guide to another is that guide's URI.

use rmcp::ErrorData;
use rmcp::model::{MetaObject, Resource, ResourceContents};
use serde_json::Value;

use crate::{Answer, Call};

const GUIDES: &str = "iof://guides/";
const PLUGIN_GUIDES: &str = "iof://plugin-guides/";
const MARKDOWN: &str = "text/markdown";

/// The call that lists the guides.
pub(crate) fn list() -> Call {
    get(vec!["guides".to_owned()])
}

/// The call that reads the guide `uri` names, or `None` when it names none.
pub(crate) fn read(uri: &str) -> Option<Call> {
    let (route, name) = match (uri.strip_prefix(GUIDES), uri.strip_prefix(PLUGIN_GUIDES)) {
        (Some(name), _) => ("guides", name),
        (_, Some(name)) => ("plugin-guides", name),
        _ => return None,
    };
    let name = name.split('#').next().unwrap_or_default();
    (!name.is_empty() && !name.contains('/')).then(|| get(vec![route.to_owned(), name.to_owned()]))
}

fn get(path: Vec<String>) -> Call {
    Call {
        method: "GET".to_owned(),
        path,
        query: Vec::new(),
        project: None,
        body: None,
    }
}

fn uri(guide: &Value) -> String {
    let name = guide["name"].as_str().unwrap_or_default();
    match guide["plugin"].as_str() {
        Some(_) => format!("{PLUGIN_GUIDES}{name}"),
        None => format!("{GUIDES}{name}"),
    }
}

/// The API's answer, or the error an MCP client is told.
fn answered(answer: Result<Answer, String>) -> Result<Value, ErrorData> {
    let answer = answer.map_err(|why| ErrorData::internal_error(why, None))?;
    let body = answer.body.unwrap_or_default();
    match answer.status {
        200 => Ok(body),
        404 => Err(ErrorData::resource_not_found(
            body["error"].as_str().unwrap_or("no such guide").to_owned(),
            None,
        )),
        status => Err(ErrorData::internal_error(
            format!(
                "the API answered {status}: {}",
                body["error"].as_str().unwrap_or("no reason given")
            ),
            None,
        )),
    }
}

/// The resources in the API's list of guides, in its order: IoF's group by group, each
/// with its group first in its description and as `group` in its metadata, then the
/// plugins'.
pub(crate) fn resources(answer: Result<Answer, String>) -> Result<Vec<Resource>, ErrorData> {
    let listed = answered(answer)?;
    Ok(listed["guides"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|guide| {
            let name = guide["name"].as_str().unwrap_or_default();
            let mut description = guide["summary"].as_str().unwrap_or_default().to_owned();
            if let Some(plugin) = guide["plugin"].as_str() {
                description = format!("The {plugin} plugin's guide. {description}");
            }
            let group = guide["group"].as_str();
            if let Some(group) = group {
                description = format!("{group}: {description}");
            }
            let resource = Resource::new(uri(guide), name)
                .with_title(guide["title"].as_str().unwrap_or(name))
                .with_description(description.trim())
                .with_mime_type(MARKDOWN);
            match group {
                Some(group) => {
                    let mut meta = serde_json::Map::new();
                    meta.insert("group".to_owned(), Value::from(group));
                    resource.with_meta(MetaObject(meta))
                }
                None => resource,
            }
        })
        .collect())
}

/// The guide the API read, its links to other guides as their URIs.
pub(crate) fn contents(answer: Result<Answer, String>) -> Result<ResourceContents, ErrorData> {
    let guide = answered(answer)?;
    let markdown = guide["markdown"].as_str().unwrap_or_default();
    let text = iof_guides::links(markdown, |destination| {
        let (name, fragment) = iof_guides::linked_guide(destination)?;
        Some(format!("{GUIDES}{name}{fragment}"))
    });
    Ok(ResourceContents::TextResourceContents {
        uri: uri(&guide),
        mime_type: Some(MARKDOWN.to_owned()),
        text,
        meta: None,
    })
}
