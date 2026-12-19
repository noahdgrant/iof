import { expect, it } from "vitest";

import type { Session } from "../api/client.ts";
import { admin, levelWords, mayOnFlag, standing } from "./person.ts";

const MEMBER = ["devices.read", "change-log.read", "flags.set", "flags.disable"];
const session = (given: Partial<Session>) => ({ level: "member", permissions: MEMBER, system_admin: false, ...given }) as Session;

it("counts a project admin, and a system admin who is one in every project, as the project's admin", () => {
  expect(admin(session({ level: "project_admin" }))).toBe(true);
  expect(admin(session({ level: "project_admin", system_admin: true }))).toBe(true);
  expect(admin(session({}))).toBe(false);
  expect(admin(session({ level: "viewer" }))).toBe(false);
  expect(admin(undefined)).toBe(false);
});

it("lets a member change only the flags they or their teams own, and a project admin every flag", () => {
  expect(mayOnFlag(session({}), "flags.set", { owned: true })).toBe(true);
  expect(mayOnFlag(session({}), "flags.set", { owned: false })).toBe(false);
  expect(mayOnFlag(session({}), "flags.set", {})).toBe(false);
  expect(mayOnFlag(session({}), "flags.delete", { owned: true })).toBe(false);
  expect(mayOnFlag(session({ level: "project_admin", permissions: [...MEMBER, "flags.delete"] }), "flags.delete", { owned: false })).toBe(true);
  expect(mayOnFlag(session({ level: "viewer", permissions: ["devices.read"] }), "flags.set", { owned: true })).toBe(false);
});

it("names each level in words, and no level as none", () => {
  expect(["viewer", "member", "project_admin", null].map((level) => levelWords(level as Session["level"]))).toEqual([
    "Viewer",
    "Member",
    "Project admin",
    "No level",
  ]);
});

it("says who the person is here: a system admin as one, then their level in the project", () => {
  expect(standing(session({}))).toBe("member");
  expect(standing(session({ level: null, permissions: [] }))).toBe("no level");
  expect(standing(session({ level: "project_admin", system_admin: true }))).toBe("system admin");
});
