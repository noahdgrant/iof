import { expect, it } from "vitest";

import type { Session } from "../api/client.ts";
import { accessOf, draftOf, lacks, reach, whole } from "./describe.ts";

const session = (changes: Partial<Session>) => ({ permissions: [], groups: null, own_flags: false, ...changes }) as unknown as Session;
const holder = { role: "operator", groups: null, own_flags: false };

it("says what a person or key reaches", () => {
  expect(reach(holder)).toEqual({ role: "operator", devices: "Every device", flags: "Every flag" });
  expect(reach({ ...holder, groups: ["lab", "north"], own_flags: true })).toEqual({
    role: "operator",
    devices: "lab, north",
    flags: "Own flags only",
  });
  expect(reach({ ...holder, role: null }).role).toBe("No role");
  expect(reach({ ...holder, role: null, kind: "connector" }).role).toBe("Connector");
  // An install admin's role in the project says nothing: they have the admin role in every one.
  expect(reach({ ...holder, role: "viewer", install_admin: true }).role).toBe("Install admin");
});

it("finds what a person lacks to give a role", () => {
  const role = { name: "stopper", built_in: false, permissions: ["flags.disable" as const, "flags.set" as const] };
  expect(lacks(session({ permissions: ["flags.disable", "flags.set"] }), role)).toEqual([]);
  expect(lacks(session({ permissions: ["flags.disable"] }), role)).toEqual(["flags.set"]);
});

it("starts a form with what is there, inside the person's own limits", () => {
  expect(draftOf(session({}), { ...holder, groups: ["lab"] })).toEqual({ role: "operator", limited: true, groups: ["lab"], ownFlags: false });
  expect(draftOf(session({ groups: ["lab"], own_flags: true }))).toEqual({ role: "", limited: true, groups: [], ownFlags: true });
});

it("sends no groups for every device, and refuses a limit to none", () => {
  const draft = { role: "viewer", limited: false, groups: ["lab"], ownFlags: false };
  expect(accessOf(draft)).toEqual({ role: "viewer", own_flags: false });
  expect(accessOf({ ...draft, limited: true })).toEqual({ role: "viewer", own_flags: false, groups: ["lab"] });
  expect(whole(draft)).toBe(true);
  expect(whole({ ...draft, limited: true, groups: [] })).toBe(false);
  expect(whole({ ...draft, role: "" })).toBe(false);
});
