/** What a guide's page reads from its tree of parts (design/ui.md, "Guides"): its text, its
 * callouts and its contents. Each is a pure function of the parts the server sent. */
import type { components } from "../api/schema";

export type Part = components["schemas"]["GuidePart"];
export type Node = components["schemas"]["GuideNode"];

/** The text of a part and of the parts in it, as a reader sees it. */
export function textOf(part: Part): string {
  return typeof part === "string" ? part : part.children.map(textOf).join("");
}

/** Whether a paragraph is a callout: it opens with a whole sentence in bold, such as "**The
 * keys here are for trying IoF only.** The container ...", the way a guide writes a warning.
 * A bold phrase that runs on into the sentence, such as "**In a second terminal**, also ...",
 * is not one. Only a paragraph of the guide's own is asked, never one in a list or a quote
 * (Content.tsx). */
export function isCallout(node: Node): boolean {
  if (node.tag !== "p") return false;
  const [first] = node.children;
  if (typeof first !== "object" || first.tag !== "strong") return false;
  return /[.!]$/.test(textOf(first).trim());
}

/** One heading a guide's contents list names. */
export type Entry = { id: string; text: string; level: 2 | 3 };

/** The h2 and h3 headings of a guide, in order, for its contents list. */
export function contents(parts: Part[]): Entry[] {
  const entries: Entry[] = [];
  for (const part of parts) {
    if (typeof part === "string" || (part.tag !== "h2" && part.tag !== "h3") || !part.id) continue;
    entries.push({ id: part.id, text: textOf(part).trim(), level: part.tag === "h2" ? 2 : 3 });
  }
  return entries;
}

/** The fewest headings a guide has for its page to show a contents list beside it. */
export const FEWEST_FOR_CONTENTS = 3;

/** Whether a guide is long enough to show a contents list beside it. */
export const showsContents = (entries: Entry[]) => entries.length >= FEWEST_FOR_CONTENTS;

/** The heading of the section being read: the last whose top has passed `line`, a distance
 * from the top of the window, or at the end of the page the last of them, since a short last
 * section never reaches the line. None before the first. `tops` are in the guide's order. */
export function reading(tops: { id: string; top: number }[], line: number, atEnd: boolean): string | undefined {
  if (atEnd && tops.length > 0) return tops.at(-1)!.id;
  let current: string | undefined;
  for (const { id, top } of tops) {
    if (top > line) break;
    current = id;
  }
  return current;
}
