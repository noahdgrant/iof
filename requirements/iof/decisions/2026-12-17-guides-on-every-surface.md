# Requirements: IoF's guides on every surface, and a plugin's guide

| | |
|---|---|
| Status | Proposed |
| Date | 2026-12-17 |
| Author | Noah Grant |
| Requirements | IOF-396 to IOF-399 |

## Decision

IoF's guides, `docs/*.md` but those for working on IoF, are built into `iof-server` and `iof` from the files themselves, so each surface reads the guides of the version that runs. The operator API lists, reads and searches them with no key. The web UI has a Docs page anyone can read. `iof docs` reads them with no server. The MCP server offers them as resources. A plugin may ship a guide of its own in the description it gives, from version 0.4.0 of the plugin interface; it is listed beside IoF's where the plugin is granted.

IOF-396 to IOF-399 and the user story S23 are new.

## Context

An operator in the web UI, a firmware developer or integrator at a terminal, and an agent driving `iof` or the MCP server had to leave what they used to read a guide, and the website may describe another version. The web UI can't link to the website for them either: it loads nothing from any other host (IOF-166).

## Built in from the files

The `iof-guides` crate holds the guides with `include_str!`, through a link from its folder to `docs`, which the published crate holds as files. A list in the crate names the guides that ship, and a test fails on a file of `docs` that neither ships nor is on its list of those left out, so a new guide is not left out by mistake. A link between guides is kept as `<name>.md`, and each surface makes it its own: a page of the web UI, the command that prints it, or a resource. Any other link into the repository goes to the file on GitHub at the version's tag.

## No key for IoF's guides

They say nothing of a project, and a person who has not signed in, or a developer with no key, may want them. A plugin's guide is a project's, since the project is granted the plugin, so it needs a key or a session there.

## Shown as a tree, not HTML

The web application never renders a string as HTML (design/ui.md, "Security"), and a plugin's guide is the plugin's text. The server renders the Markdown into a tree of a fixed set of elements, with HTML in it as text, a picture as a link to it, and a link that would run something as its text, and the page builds its own elements from that.

## Alternatives

**Linking to the website.** It may describe another version, and the web UI loads nothing from another host.

**Copying the guides into the crate.** Two copies drift; the link to `docs` keeps one.

**Rendering Markdown in the browser.** It adds packages to the application, and the server would still have to make a plugin's text safe for the API's other callers.
