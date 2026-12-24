//! IoF's guides and the plugins' guides through the operator API (IOF-396 to IOF-399). The
//! guides are those of `docs`, as the `iof-guides` crate builds them in, and the plugin's is
//! the probe's of `server/plugins`.

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use serde_json::{Value, json};
use tower::ServiceExt;

#[allow(dead_code)]
#[path = "support/plugins.rs"]
mod support;
use support::{Install, MEMORY, TIMEOUT, component};

/// Calls the server with no key.
async fn open(install: &Install, path: &str) -> (StatusCode, Value) {
    let request = Request::builder().uri(path).body(Body::empty()).unwrap();
    let response = install.router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn names(list: &Value) -> Vec<String> {
    list["guides"]
        .as_array()
        .unwrap()
        .iter()
        .map(|guide| guide["name"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test]
async fn every_guide_that_ships_is_listed_and_read_with_no_key_as_this_version_has_it() {
    let install = Install::new().await;
    let (status, list) = open(&install, "/v1/guides").await;
    assert_eq!(status, StatusCode::OK, "{list}");
    let shipped: Vec<&str> = iof_guides::all().iter().map(|guide| guide.name).collect();
    assert_eq!(names(&list), shipped);
    assert!(shipped.contains(&"zephyr") && shipped.contains(&"migrate-from-flagd"));
    let first = &list["guides"][0];
    assert_eq!(first["plugin"], Value::Null);
    assert!(!first["summary"].as_str().unwrap().is_empty());

    for guide in iof_guides::all() {
        let (status, read) = open(&install, &format!("/v1/guides/{}", guide.name)).await;
        assert_eq!(status, StatusCode::OK, "{}: {read}", guide.name);
        assert_eq!(read["markdown"], guide.markdown());
        assert_eq!(read["title"], guide.title());
        assert_eq!(read["content"][0]["tag"], "h1", "{}", guide.name);
    }
    let (status, _) = open(&install, "/v1/guides/release").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = open(&install, "/v1/guides/hardware-tests").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn the_releases_are_listed_with_no_key_and_each_ones_notes_read_by_its_version() {
    let install = Install::new().await;
    let (status, listed) = open(&install, "/v1/release-notes").await;
    assert_eq!(status, StatusCode::OK, "{listed}");
    assert_eq!(listed["version"], env!("CARGO_PKG_VERSION"));
    let releases = listed["releases"].as_array().unwrap();
    assert_eq!(releases[0]["version"], env!("CARGO_PKG_VERSION"));
    assert!(releases.len() > 1, "{listed}");
    for release in releases {
        let version = release["version"].as_str().unwrap();
        let (status, notes) = open(&install, &format!("/v1/release-notes/{version}")).await;
        assert_eq!(status, StatusCode::OK, "{notes}");
        for field in ["version", "date", "breaking", "changes"] {
            assert_eq!(notes[field], release[field], "{version}");
        }
        // Its notes alone: each section under it, and no other release's heading.
        let headings: Vec<&Value> = notes["content"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|part| part["tag"] == "h2" || part["tag"] == "h3")
            .collect();
        assert!(!headings.is_empty(), "{version}");
        assert!(headings.iter().all(|part| part["tag"] == "h3"), "{version}");
    }
    let (status, _) = open(&install, "/v1/release-notes/999.0.0").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn each_of_iofs_guides_is_listed_with_its_group_and_the_groups_in_order() {
    let install = Install::new().await;
    let (status, list) = open(&install, "/v1/guides").await;
    assert_eq!(status, StatusCode::OK, "{list}");
    let groups: Vec<&str> = list["groups"]
        .as_array()
        .unwrap()
        .iter()
        .map(|group| group["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        groups,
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
    let starts: Vec<&serde_json::Value> = list["groups"]
        .as_array()
        .unwrap()
        .iter()
        .map(|group| &group["start"])
        .collect();
    assert_eq!(
        starts,
        ["tour", "flags", "install", "firmware", "connect", "plugins",]
            .map(serde_json::Value::from)
            .iter()
            .chain([&serde_json::Value::Null])
            .collect::<Vec<_>>()
    );
    let goals = list["groups"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|group| group["goal"].is_string())
        .count();
    assert_eq!(goals, 5, "{list}");
    assert!(
        list["groups"]
            .as_array()
            .unwrap()
            .iter()
            .all(|group| !group["summary"].as_str().unwrap().is_empty()),
        "{list}"
    );
    for (listed, guide) in list["guides"]
        .as_array()
        .unwrap()
        .iter()
        .zip(iof_guides::all())
    {
        assert_eq!(listed["group"], guide.group().name(), "{listed}");
    }
    let (_, read) = open(&install, "/v1/guides/zephyr").await;
    assert_eq!(read["group"], "Add to firmware");
}

#[tokio::test]
async fn a_search_still_finds_a_migration_guide_with_its_group() {
    let install = Install::new().await;
    let (status, found) = open(&install, "/v1/guides?q=golioth").await;
    assert_eq!(status, StatusCode::OK, "{found}");
    assert_eq!(names(&found), ["migrate-from-golioth"]);
    assert_eq!(found["guides"][0]["group"], "Migrate");
    assert_eq!(
        found["groups"].as_array().unwrap().len(),
        iof_guides::Group::ALL.len()
    );
}

#[tokio::test]
async fn a_link_between_two_guides_goes_to_the_other_guides_page() {
    let install = Install::new().await;
    let (_, read) = open(&install, "/v1/guides/esp-idf").await;
    assert!(
        read["markdown"]
            .as_str()
            .unwrap()
            .contains("](firmware.md)")
    );
    let content = read["content"].to_string();
    assert!(content.contains(r#""href":"/docs/firmware""#), "{content}");
}

#[tokio::test]
async fn a_code_block_says_its_language_as_the_api_document_says() {
    let install = Install::new().await;
    let (_, read) = open(&install, "/v1/guides/quickstart").await;
    let content = read["content"].to_string();
    assert!(content.contains(r#""lang":"mermaid""#), "{content}");
    assert!(content.contains(r#""lang":"sh""#), "{content}");
    let document: Value = serde_json::from_str(iof_server::api::OPENAPI).unwrap();
    let lang = &document["components"]["schemas"]["GuideNode"]["properties"]["lang"];
    assert_eq!(lang["type"], "string", "{lang}");
}

#[tokio::test]
async fn a_search_finds_a_guide_by_words_in_its_body() {
    let install = Install::new().await;
    let (status, found) = open(&install, "/v1/guides?q=nvs_flash%20SDKCONFIG").await;
    assert_eq!(status, StatusCode::OK, "{found}");
    assert_eq!(names(&found), ["esp-idf"]);
    let matches = found["guides"][0]["matches"].as_array().unwrap();
    assert!(!matches.is_empty());
    assert!(matches[0]["line"].as_u64().unwrap() > 1);
    assert!(
        matches
            .iter()
            .any(|excerpt| excerpt["text"].as_str().unwrap().contains("sdkconfig"))
    );
}

#[tokio::test]
async fn a_search_of_too_many_words_or_bytes_is_refused() {
    let install = Install::new().await;
    let many: Vec<String> = (0..33).map(|n| format!("w{n}")).collect();
    let many = many.join("%20");
    let (status, refused) = open(&install, &format!("/v1/guides?q={many}")).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{refused}");
    let long = "f".repeat(1025);
    let (status, refused) = open(&install, &format!("/v1/guides?q={long}")).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{refused}");
    // The same word many times is one word.
    let same = vec!["flag"; 200].join("%20");
    let (status, found) = open(&install, &format!("/v1/guides?q={same}")).await;
    assert_eq!(status, StatusCode::OK, "{found}");
    assert!(!names(&found).is_empty());
}

#[tokio::test]
async fn a_bad_key_is_refused_even_for_a_guide() {
    let install = Install::new().await;
    let (status, _) = install
        .call("nonsense", "default", Method::GET, "/v1/guides", None)
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = install
        .call(
            &install.connector,
            "default",
            Method::GET,
            "/v1/guides",
            None,
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

/// A key in `project` who is a viewer.
async fn viewer(install: &Install, project: &str, name: &str) -> String {
    let body = json!({"name": name, "kind": "operator", "role": "viewer"});
    let (status, made) = install
        .call(&install.root, project, Method::POST, "/v1/keys", Some(body))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    made["key"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn a_plugins_guide_is_read_where_it_is_granted_on_or_off_and_gone_once_removed() {
    let install = Install::new().await;
    install
        .install("probe", &component("probe"), MEMORY, TIMEOUT)
        .await;
    install
        .grant("probe", json!({"projects": ["default"]}))
        .await;
    let here = viewer(&install, "default", "here").await;
    let there = viewer(&install, "lab", "there").await;

    // Off in the project it is granted, and listed there beside IoF's.
    assert_eq!(install.show("probe").await["enabled"], false);
    let (status, list) = install
        .call(&here, "default", Method::GET, "/v1/guides", None)
        .await;
    assert_eq!(status, StatusCode::OK, "{list}");
    let theirs: Vec<&Value> = list["guides"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|guide| guide["plugin"] == "probe")
        .collect();
    assert_eq!(theirs.len(), 1);
    assert_eq!(theirs[0]["name"], "probe");
    assert_eq!(theirs[0]["title"], "The probe plugin");
    assert_eq!(
        theirs[0]["group"],
        Value::Null,
        "a plugin's guide is in no group"
    );
    assert_eq!(names(&list).len(), iof_guides::all().len() + 1);

    let (status, read) = install
        .call(
            &here,
            "default",
            Method::GET,
            "/v1/plugin-guides/probe",
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{read}");
    assert!(read["markdown"].as_str().unwrap().contains("quasarbloom"));
    // Control characters are taken out, but for the line break and the tab.
    assert!(
        read["markdown"]
            .as_str()
            .unwrap()
            .ends_with("Before]52;c;cHJvYmU=\tafter\n"),
        "{read}"
    );
    // Its link to IoF's guide goes to that guide's page.
    let content = read["content"].to_string();
    assert!(
        content.contains(r#""href":"/docs/plugins#write-your-own""#),
        "{content}"
    );

    let (_, found) = install
        .call(
            &here,
            "default",
            Method::GET,
            "/v1/guides?q=quasarbloom",
            None,
        )
        .await;
    assert_eq!(names(&found), ["probe"]);
    assert_eq!(found["guides"][0]["plugin"], "probe");

    // Not in a project it is not granted, nor with no key.
    let (_, list) = install
        .call(&there, "lab", Method::GET, "/v1/guides", None)
        .await;
    assert!(!names(&list).contains(&"probe".to_owned()));
    let (status, _) = install
        .call(&there, "lab", Method::GET, "/v1/plugin-guides/probe", None)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (_, list) = open(&install, "/v1/guides?q=quasarbloom").await;
    assert_eq!(list["guides"], json!([]));
    let (status, _) = open(&install, "/v1/plugin-guides/probe").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // A system admin reads every installed plugin's, in any project.
    let (status, _) = install
        .call(
            &install.root,
            "lab",
            Method::GET,
            "/v1/plugin-guides/probe",
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK);

    install.ok(Method::DELETE, "/v1/plugins/probe", None).await;
    let (_, list) = install
        .call(&here, "default", Method::GET, "/v1/guides", None)
        .await;
    assert!(!names(&list).contains(&"probe".to_owned()));
    let (status, _) = install
        .call(
            &here,
            "default",
            Method::GET,
            "/v1/plugin-guides/probe",
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_plugin_in_another_language_ships_a_guide_too() {
    let install = Install::new().await;
    let text = wat::parse_str(include_str!("support/text.wat")).unwrap();
    install.install("text", &text, 1 << 20, TIMEOUT).await;
    let (status, read) = install
        .call(
            &install.root,
            "default",
            Method::GET,
            "/v1/plugin-guides/text",
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{read}");
    assert_eq!(read["title"], "The text plugin");
}

#[test]
fn the_api_document_names_every_tag_a_guide_is_shown_with() {
    let document: Value = serde_json::from_str(iof_server::api::OPENAPI).unwrap();
    let tags = &document["components"]["schemas"]["GuideNode"]["properties"]["tag"]["enum"];
    assert_eq!(tags, &json!(iof_guides::TAGS));
}
