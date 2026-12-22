import { expect, it } from "vitest";

import { ROLES, shownRole } from "./describe.ts";

const holder = { role: "editor" as const };

it("says the role of a person or a key in the project", () => {
  expect(shownRole(holder)).toBe("Editor");
  expect(shownRole({ role: "project_admin" })).toBe("Project admin");
  expect(shownRole({ role: null })).toBe("No role");
  expect(shownRole({ role: null, kind: "connector" })).toBe("Connector");
  // A system admin's role in the project says nothing: they are a project admin in every one.
  expect(shownRole({ role: "project_admin", system_admin: true })).toBe("System admin");
});

it("offers the three roles of a project, from the least to the most", () => {
  expect(Object.keys(ROLES)).toEqual(["viewer", "editor", "project_admin"]);
  for (const { says } of Object.values(ROLES)) expect(says).not.toBe("");
});
