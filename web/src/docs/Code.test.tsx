import { renderToStaticMarkup } from "react-dom/server";
import { expect, it } from "vitest";

import { CodeBlock, copiedText, drawing } from "./Code.tsx";
import { Content } from "./Content.tsx";
import type { Node } from "./parts.ts";

const block = (text: string, lang?: string): Node => ({
  tag: "pre",
  children: [{ tag: "code", ...(lang ? { lang } : {}), children: [text] }],
});

it("copies a block's text as the server's parts hold it, markup and all, as text, but its last line break", () => {
  const code = 'iof flag set new-greeting on\n<b>"$@"</b>\n';
  expect(copiedText(block(code, "sh"))).toBe('iof flag set new-greeting on\n<b>"$@"</b>');
  expect(copiedText({ tag: "pre", children: ["<script>alert(1)</script>\n"] })).toBe("<script>alert(1)</script>");
});

it("shows a block's language, its tokens as spans of text and a button to copy it", () => {
  const markup = renderToStaticMarkup(<CodeBlock node={block('iof flag set "<b>x</b>"\n', "sh")} />);
  expect(markup).toContain("<span>sh</span>");
  expect(markup).toContain('<span class="tok-cmd">iof</span>');
  expect(markup).toContain('<span class="tok-str">&quot;&lt;b&gt;x&lt;/b&gt;&quot;</span>');
  expect(markup).toMatch(/<button type="button" class="copy">.*Copy<\/button>/);
});

it("shows a diagram as its code until it is drawn, and keeps it there when drawing fails", async () => {
  const markup = renderToStaticMarkup(<CodeBlock node={block("flowchart LR\n  A --> B\n", "mermaid")} />);
  expect(markup).toContain("flowchart LR");
  expect(markup).not.toContain("<figure");

  const broken = () => Promise.reject(new Error("the chunk did not load"));
  expect(await drawing(broken, "d", "flowchart LR")).toBeUndefined();
  const failing = async () => () => Promise.reject(new Error("bad diagram"));
  expect(await drawing(failing, "d", "flowchart ???")).toBeUndefined();
  const drawn = async () => async (id: string, source: string) => ({ id, source });
  expect(await drawing(drawn, "d", "flowchart LR\n")).toEqual({ id: "d", source: "flowchart LR\n" });
});

it("gives each heading below the title a link to itself", () => {
  const markup = renderToStaticMarkup(
    <Content
      parts={[
        { tag: "h1", id: "title", children: ["Title"] },
        { tag: "h2", id: "1-start-it", children: ["1. Start it"] },
      ]}
    />,
  );
  expect(markup).toContain('<h1 id="title">Title</h1>');
  // The link is beside the heading, so the heading's name is its text alone.
  expect(markup).toContain(
    '<div class="heading h2"><h2 id="1-start-it">1. Start it</h2><a class="anchor" href="#1-start-it" aria-label="Link to 1. Start it">#</a></div>',
  );
});

it("shows a paragraph of the guide's own that opens with a whole sentence in bold as a callout", () => {
  const warning = (): Node => ({ tag: "p", children: [{ tag: "strong", children: ["For trying only."] }, " Then stop."] });
  const markup = renderToStaticMarkup(
    <Content
      parts={[
        warning(),
        { tag: "p", children: [{ tag: "strong", children: ["In a second terminal"] }, ", also here:"] },
        { tag: "ul", children: [{ tag: "li", children: [warning()] }] },
        { tag: "blockquote", children: [warning()] },
      ]}
    />,
  );
  expect(markup.match(/class="callout" role="note"/g)).toHaveLength(1);
  expect(markup).toContain("<p><strong>In a second terminal</strong>, also here:</p>");
});
