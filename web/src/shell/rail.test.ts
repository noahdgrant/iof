import { expect, it } from "vitest";

import type { Session } from "../api/client.ts";
import { RAIL, standing } from "./rail.ts";

it("shows the stale flags to those who may read devices, as the API does", () => {
  const stale = RAIL.flatMap(({ pages }) => pages).find(({ to }) => to === "/stale")!;
  const shown = (permissions: string[]) => stale.shown?.({ permissions } as Session) ?? true;
  expect(shown(["devices.read"])).toBe(true);
  expect(shown(["flags.create"])).toBe(false);
});

it("shows an install admin as one, beside their role in the project", () => {
  const session = (given: Partial<Session>) => ({ install_admin: false, role: "admin", groups: null, own_flags: false, ...given }) as Session;
  expect(standing(session({ install_admin: true }))).toBe("install admin; admin in this project");
  expect(standing(session({}))).toBe("admin");
  expect(standing(session({ role: "operator", groups: ["lab"], own_flags: true }))).toBe("operator, limited to lab, own flags only");
});

it("shows the project settings to the project's admins and to those who may set its requirement or its standing exclusions", () => {
  const settings = RAIL.flatMap(({ pages }) => pages).find(({ to }) => to === "/project-settings")!;
  const shown = (given: Partial<Session>) => settings.shown!({ role: "operator", permissions: [], groups: null, own_flags: false, ...given } as Session);
  expect(shown({ role: "admin" })).toBe(true);
  expect(shown({ permissions: ["flag-templates.manage"] })).toBe(true);
  expect(shown({ permissions: ["flag-templates.manage"], groups: ["lab"] })).toBe(false);
  expect(shown({ permissions: ["flag-templates.manage"], own_flags: true })).toBe(false);
  expect(shown({ permissions: ["standing-exclusions.manage"] })).toBe(true);
  expect(shown({ permissions: ["standing-exclusions.manage"], groups: ["lab"] })).toBe(false);
  expect(shown({ role: "viewer", permissions: ["devices.read"] })).toBe(false);
});

it("shows the plugin actions to anyone with a role in the project", () => {
  const actions = RAIL.flatMap(({ pages }) => pages).find(({ to }) => to === "/plugin-actions")!;
  expect(actions.shown!({ role: "viewer" } as Session)).toBe(true);
  expect(actions.shown!({ role: null } as Session)).toBe(false);
});
