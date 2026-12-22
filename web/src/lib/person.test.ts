import { expect, it } from "vitest";

import type { Session } from "../api/client.ts";
import { admin, roleWords, mayOnFlag, standing } from "./person.ts";

const EDITOR = ["devices.read", "change-log.read", "flags.set", "flags.disable"];
const session = (given: Partial<Session>) => ({ role: "editor", permissions: EDITOR, system_admin: false, ...given }) as Session;

it("counts a project admin, and a system admin who is one in every project, as the project's admin", () => {
  expect(admin(session({ role: "project_admin" }))).toBe(true);
  expect(admin(session({ role: "project_admin", system_admin: true }))).toBe(true);
  expect(admin(session({}))).toBe(false);
  expect(admin(session({ role: "viewer" }))).toBe(false);
  expect(admin(undefined)).toBe(false);
});

it("lets an editor change only the flags they or their teams own, and a project admin every flag", () => {
  expect(mayOnFlag(session({}), "flags.set", { owned: true })).toBe(true);
  expect(mayOnFlag(session({}), "flags.set", { owned: false })).toBe(false);
  expect(mayOnFlag(session({}), "flags.set", {})).toBe(false);
  expect(mayOnFlag(session({}), "flags.delete", { owned: true })).toBe(false);
  expect(mayOnFlag(session({ role: "project_admin", permissions: [...EDITOR, "flags.delete"] }), "flags.delete", { owned: false })).toBe(true);
  expect(mayOnFlag(session({ role: "viewer", permissions: ["devices.read"] }), "flags.set", { owned: true })).toBe(false);
});

it("names each role in words, and no role as none", () => {
  expect(["viewer", "editor", "project_admin", null].map((role) => roleWords(role as Session["role"]))).toEqual([
    "Viewer",
    "Editor",
    "Project admin",
    "No role",
  ]);
});

it("says who the person is here: a system admin as one, then their role in the project", () => {
  expect(standing(session({}))).toBe("editor");
  expect(standing(session({ role: null, permissions: [] }))).toBe("no role");
  expect(standing(session({ role: "project_admin", system_admin: true }))).toBe("system admin");
});
