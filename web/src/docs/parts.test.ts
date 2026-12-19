import { expect, it } from "vitest";

import { contents, isCallout, type Node, reading, showsContents, textOf } from "./parts.ts";

const p = (...children: Node["children"]): Node => ({ tag: "p", children });
const strong = (text: string): Node => ({ tag: "strong", children: [text] });

it("marks as a callout only a paragraph that opens with a whole sentence in bold", () => {
  expect(isCallout(p(strong("The keys here are for trying IoF only."), " The container makes new ones."))).toBe(true);
  expect(isCallout(p(strong("Stop first!")))).toBe(true);
  expect(isCallout(p(strong("In a second terminal"), ", also at the repository's root:"))).toBe(false);
  expect(isCallout(p(strong("MQTT"), " is ready."))).toBe(false);
  expect(isCallout(p("Run it. ", strong("Then stop.")))).toBe(false);
  expect(isCallout({ tag: "li", children: [strong("A whole sentence.")] })).toBe(false);
});

it("lists a guide's h2 and h3 headings, in order, with their text", () => {
  const parts: Node[] = [
    { tag: "h1", id: "title", children: ["Title"] },
    p("Intro"),
    { tag: "h2", id: "1-start-it", children: ["1. Start ", { tag: "code", children: ["it"] }] },
    { tag: "h3", id: "on-linux", children: ["On Linux"] },
    { tag: "h4", id: "deeper", children: ["Deeper"] },
    { tag: "h2", id: "next", children: ["Next"] },
  ];
  expect(contents(parts)).toEqual([
    { id: "1-start-it", text: "1. Start it", level: 2 },
    { id: "on-linux", text: "On Linux", level: 3 },
    { id: "next", text: "Next", level: 2 },
  ]);
  expect(textOf(parts[2]!)).toBe("1. Start it");
});

it("shows a contents list only beside a guide with at least three headings", () => {
  const entry = (id: string) => ({ id, text: id, level: 2 as const });
  expect(showsContents([entry("a"), entry("b")])).toBe(false);
  expect(showsContents([entry("a"), entry("b"), entry("c")])).toBe(true);
});

it("marks the last heading that has passed the line, and the last at the end of the page", () => {
  const tops = [
    { id: "a", top: -400 },
    { id: "b", top: 60 },
    { id: "c", top: 700 },
  ];
  expect(reading(tops, 120, false)).toBe("b");
  expect(reading(tops, 40, false)).toBe("a");
  expect(reading([{ id: "a", top: 300 }], 120, false)).toBeUndefined();
  expect(reading(tops, 120, true)).toBe("c");
  expect(reading([], 120, true)).toBeUndefined();
});
