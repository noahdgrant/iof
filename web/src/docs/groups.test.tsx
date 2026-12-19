import { renderToStaticMarkup } from "react-dom/server";
import { expect, it } from "vitest";

import type { components } from "../api/schema";
import { goals, Group, type GuideGroup, headingId, kind, split } from "./groups.tsx";

type Listed = components["schemas"]["GuideListed"];

const group = (name: string, start: string | null, goal: string | null = null): GuideGroup => ({
  name,
  summary: "What it is for.",
  goal,
  start,
});

const guide = (name: string, of: string): Listed => ({ name, title: name, summary: "About it.", group: of, plugin: null });

const GROUPS = [
  group("Learn IoF", "tour", "Who it is for."),
  group("Add to firmware", "firmware", "Firmware developers."),
  group("Extend IoF", "plugins"),
  group("Migrate", null),
];

const GUIDES = [
  guide("try-it", "Learn IoF"),
  guide("tour", "Learn IoF"),
  guide("firmware", "Add to firmware"),
  guide("zephyr", "Add to firmware"),
  guide("plugins", "Extend IoF"),
  guide("migrate-from-unleash", "Migrate"),
];

it("labels each group's section by its heading, with an ID of one token", () => {
  for (const { name } of GROUPS) {
    const markup = renderToStaticMarkup(
      <Group group={group(name, null)}>
        <p>Guides</p>
      </Group>,
    );
    const labelledBy = /aria-labelledby="([^"]*)"/.exec(markup)?.[1];
    expect(labelledBy).toMatch(/^\S+$/);
    expect(markup).toContain(`<h2 id="${labelledBy}"`);
    expect(markup).toMatch(new RegExp(`<h2 id="${labelledBy}"[^>]*>${name}</h2>`));
  }
  expect(headingId("Add to firmware")).toBe("group-add-to-firmware");
  expect(new Set(GROUPS.map(({ name }) => headingId(name))).size).toBe(GROUPS.length);
});

it("chooses a group's card by its name, not where it is in the list", () => {
  expect(GROUPS.map(({ name }) => kind(name))).toEqual(["list", "list", "list", "tools"]);
  expect(kind("Something new")).toBe("list");
});

it("splits a group's guides into the one its start names and the rest, in their order", () => {
  const learn = split(GROUPS[0]!, GUIDES);
  expect(learn.start?.name).toBe("tour");
  expect(learn.rest.map(({ name }) => name)).toEqual(["try-it"]);

  const migrate = split(GROUPS[3]!, GUIDES);
  expect(migrate.start).toBeUndefined();
  expect(migrate.rest.map(({ name }) => name)).toEqual(["migrate-from-unleash"]);

  // A start guide that is not listed leaves every guide in the rest.
  expect(split(group("Learn IoF", "gone"), GUIDES).rest).toHaveLength(2);
});

it("offers a place to start for each group with a goal and a start guide, in the groups' order", () => {
  expect(goals(GROUPS, GUIDES).map(({ group, goal, start }) => [group.name, goal, start.name])).toEqual([
    ["Learn IoF", "Who it is for.", "tour"],
    ["Add to firmware", "Firmware developers.", "firmware"],
  ]);
  // A group with a goal whose start guide is not listed is left out.
  expect(goals([group("Learn IoF", "gone", "Who it is for.")], GUIDES)).toEqual([]);
});
