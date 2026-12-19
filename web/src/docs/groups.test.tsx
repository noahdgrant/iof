import { renderToStaticMarkup } from "react-dom/server";
import { expect, it } from "vitest";

import { Group, headingId, kind } from "./groups.tsx";

const GROUPS = ["Get started", "Firmware", "Run the server", "Migrate"];

it("labels each group's section by its heading, with an ID of one token", () => {
  for (const name of GROUPS) {
    const markup = renderToStaticMarkup(
      <Group group={{ name, summary: "What it is for." }}>
        <p>Guides</p>
      </Group>,
    );
    const labelledBy = /aria-labelledby="([^"]*)"/.exec(markup)?.[1];
    expect(labelledBy).toMatch(/^\S+$/);
    expect(markup).toContain(`<h2 id="${labelledBy}"`);
    expect(markup).toMatch(new RegExp(`<h2 id="${labelledBy}"[^>]*>${name}</h2>`));
  }
  expect(headingId("Get started")).toBe("group-get-started");
  expect(new Set(GROUPS.map(headingId)).size).toBe(GROUPS.length);
});

it("chooses a group's card by its name, not where it is in the list", () => {
  expect(GROUPS.map(kind)).toEqual(["steps", "list", "list", "tools"]);
  expect(["Migrate", "Get started"].map(kind)).toEqual(["tools", "steps"]);
  expect(kind("Something new")).toBe("list");
});
