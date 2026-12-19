# Guides as documentation: Prism's tokens for code, and Mermaid for diagrams

| | |
|---|---|
| Status | Proposed |
| Date | 2026-12-18 |
| Author | Noah Grant |
| Design | [web UI design](../../ui.md#guides), [server design](../../server.md#guides) |
| Requirements | IOF-396, IOF-399 |

## Decision

A guide's page in the web UI colours its code with Prism and draws its Mermaid diagrams with the Mermaid library, and its text is still never rendered as HTML (IOF-396, IOF-399).

The server keeps the language a fenced code block names, the first word of its info string, as `lang` on the block's `code` in a guide's `content`. That is an addition to the API; `iof docs` and the MCP server, which give the Markdown, are unchanged.

Prism (MIT) is pinned and loaded for the languages the guides use: sh, C, C++, CMake, CSV, Go, JSON, Python, Rust, TOML, YAML and XML. The page asks it only for tokens, `Prism.tokenize`, and shows each as a span of text with a class the theme colours. Its functions that give HTML, `highlight` and those that colour the page by themselves, are refused by the lint, and it is told before it loads to colour nothing by itself. In a shell, the first word of a line is marked as the command, which Prism leaves plain unless it knows the program. A language Prism is not loaded for is shown plain.

A paragraph of the guide's own, not in a list or a quote, that opens with a whole sentence in bold is a callout. This replaces the issue's "a paragraph whose sole child is bold": no guide has such a paragraph, and the warnings the guides write, such as the quickstart's "**The keys here are for trying IoF only.** The container ...", open with a bold sentence and go on. A bold phrase that runs into its sentence, "**In a second terminal**, also ...", is not one, and the guides that opened a paragraph with a bold sentence that was no warning are reworded.

A guide's HTML comments are shown on no surface; the server and `iof` take them out of what they give.

Mermaid (MIT, version 13) draws a block whose language is `mermaid`, at `securityLevel: "strict"`. It is loaded by a dynamic import, so the bundle has it in chunks of its own that only a guide with a diagram asks for. Version 13 draws with no DOM and gives SVG text with no style element and its colours as custom properties the page sets from the theme. The page parses that text as XML, never as HTML, keeps only the SVG elements of shapes, text, links and what they refer to, so a script, an animation, a picture or an element that holds HTML is removed, takes out every handler and every link that is not to http, https or a part of the page, and sets each style the drawing had one property at a time through the CSSOM, which the content security policy allows where it refuses a style attribute. The drawing is named by the diagram's own `accTitle` and `accDescr`. The code shows until the drawing is ready, and stays when the library can't load or the diagram can't be drawn. The notices Mermaid's packages ship for the code they bundle from others are added to the application's licence notices.

## Context

The guides were accurate but plain: no contents beside a long one, no way to link to a heading or copy code, and code and tables shown raw. The quickstart has a Mermaid flowchart, which was shown as its source. The content security policy allows scripts and styles from the server alone, and the application never renders a string as HTML.

## Alternatives

**A highlighter that gives HTML, such as highlight.js by default.** Its output would have to be rendered as HTML, which the application never does.

**Shiki.** It gives tokens too, but loads TextMate grammars and a regular-expression engine far larger than Prism with the languages the guides use.

**Diagrams drawn by the server, or kept as source.** Drawing on the server would put a JavaScript engine or a second renderer in it; source alone leaves the quickstart's picture of how its parts connect unread.

**Mermaid's output set as the SVG's markup.** That renders a string as HTML, and a style attribute in it would be refused by the policy.

## Consequences

The web application gains two pinned dependencies, one of them large but loaded only for a guide with a diagram. A guide that uses a new language is shown plain until Prism is loaded for it. A plugin's guide can carry a Mermaid diagram, which is drawn at the same strict level and with the same clean-up as IoF's.
