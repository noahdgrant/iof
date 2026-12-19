/** The groups of IoF's guides on the Docs page (design/ui.md, "Guides"): each a section
 * under its heading, shown as the kind of card its name calls for, and the groups a newcomer
 * starts from, each with the guide to read first. */
import type { ReactNode } from "react";

import type { components } from "../api/schema";

export type GuideGroup = components["schemas"]["GuideGroup"];
type Listed = components["schemas"]["GuideListed"];

/** How a group's guides are shown: one card of links by the tool each leaves, or its start
 * guide first with the others listed by title and what each is about. */
export type Kind = "tools" | "list";

/** The kind of card for the group named `name`. A group the page does not know is a list. */
export function kind(name: string): Kind {
  return name === "Migrate" ? "tools" : "list";
}

/** A group's guides: the one to read first, where it has one, and the rest in their order. */
export function split(group: GuideGroup, guides: Listed[]): { start: Listed | undefined; rest: Listed[] } {
  const of = guides.filter((guide) => guide.group === group.name);
  const start = group.start === null ? undefined : of.find((guide) => guide.name === group.start);
  return { start, rest: of.filter((guide) => guide !== start) };
}

/** The places a newcomer starts from, in the groups' order: each group with a goal, and its
 * start guide. A group whose start guide is not listed is left out. */
export function goals(groups: GuideGroup[], guides: Listed[]): { group: GuideGroup; goal: string; start: Listed }[] {
  return groups.flatMap((group) => {
    const { start } = split(group, guides);
    return group.goal !== null && start ? [{ group, goal: group.goal, start }] : [];
  });
}

/** The ID of a group's heading: its name in lower case, with a `-` for each run of
 * anything but letters and digits, so it is one token an `aria-labelledby` can name. */
export const headingId = (name: string) =>
  `group-${name
    .toLowerCase()
    .replace(/[^\p{L}\p{N}]+/gu, "-")
    .replace(/^-|-$/g, "")}`;

/** A group's section, labelled by its heading, with what its guides are for. */
export function Group({ group, children }: { group: GuideGroup; children: ReactNode }) {
  const id = headingId(group.name);
  return (
    <section aria-labelledby={id} className="mt-2.5 flex flex-col gap-2">
      <header className="flex flex-wrap items-baseline gap-2.5">
        <h2 id={id} className="text-[15px] font-semibold">
          {group.name}
        </h2>
        <p className="text-ink-muted">{group.summary}</p>
      </header>
      {children}
    </section>
  );
}
