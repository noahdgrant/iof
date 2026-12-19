import { expect, it } from "vitest";

import { LEVELS, shownLevel } from "./describe.ts";

const holder = { level: "member" as const };

it("says the level of a person or a key in the project", () => {
  expect(shownLevel(holder)).toBe("Member");
  expect(shownLevel({ level: "project_admin" })).toBe("Project admin");
  expect(shownLevel({ level: null })).toBe("No level");
  expect(shownLevel({ level: null, kind: "connector" })).toBe("Connector");
  // A system admin's level in the project says nothing: they are a project admin in every one.
  expect(shownLevel({ level: "project_admin", system_admin: true })).toBe("System admin");
});

it("offers the three levels of a project, from the least to the most", () => {
  expect(Object.keys(LEVELS)).toEqual(["viewer", "member", "project_admin"]);
  for (const { says } of Object.values(LEVELS)) expect(says).not.toBe("");
});
