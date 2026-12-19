/** The groups of IoF's guides on the Docs page (design/ui.md, "Guides"): each a section
 * under its heading, shown as the kind of card its name calls for. */
import type { ReactNode } from "react";

import type { components } from "../api/schema";

export type GuideGroup = components["schemas"]["GuideGroup"];

/** How a group's guides are shown: numbered cards in the order to read them, one card of
 * links by the tool each leaves, or a list of titles with what each is about. */
export type Kind = "steps" | "tools" | "list";

/** The kind of card for the group named `name`. A group the page does not know is a list. */
export function kind(name: string): Kind {
  if (name === "Get started") return "steps";
  if (name === "Migrate") return "tools";
  return "list";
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
