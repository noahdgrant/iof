import { expect, it } from "vitest";

import type { Session } from "../api/client.ts";
import { pagesFor, RAIL, railFor, standing } from "./rail.ts";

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

it("puts Standards first under Govern, for anyone with a role in the project and never for one without", () => {
  const govern = RAIL.find(({ heading }) => heading === "Govern")!;
  expect(govern.pages[0]).toMatchObject({ to: "/standards", label: "Standards" });
  const shown = (role: string | null) => govern.pages[0]!.shown!({ role, permissions: [], groups: role === "viewer" ? ["lab"] : null, own_flags: false } as unknown as Session);
  for (const role of ["admin", "operator", "viewer"]) expect(shown(role)).toBe(true);
  expect(shown(null)).toBe(false);
});

it("shows the project settings to the project's admins and to those who may set its requirement", () => {
  const settings = RAIL.flatMap(({ pages }) => pages).find(({ to }) => to === "/project-settings")!;
  const shown = (given: Partial<Session>) => settings.shown!({ role: "operator", permissions: [], groups: null, own_flags: false, ...given } as Session);
  expect(shown({ role: "admin" })).toBe(true);
  expect(shown({ permissions: ["flag-templates.manage"] })).toBe(true);
  expect(shown({ permissions: ["flag-templates.manage"], groups: ["lab"] })).toBe(false);
  expect(shown({ permissions: ["flag-templates.manage"], own_flags: true })).toBe(false);
  // Standing exclusions are changed on the Standards page.
  expect(shown({ permissions: ["standing-exclusions.manage"] })).toBe(false);
  expect(shown({ role: "viewer", permissions: ["devices.read"] })).toBe(false);
});

it("puts each plugin's place under Release after the built-in pages, among the plugins' own pages by title", () => {
  const session = { role: "operator", permissions: ["devices.read", "flag-templates.manage"], groups: null, own_flags: false, schedules: true } as unknown as Session;
  const places = [
    { to: "/p/$plugin", params: { plugin: "tickets" }, label: "Ticket sync" },
    { to: "/p/$plugin", params: { plugin: "audit" }, label: "Audit trail" },
  ];
  const release = railFor(session, places).find(({ heading }) => heading === "Release")!;
  expect(release.pages.map(({ label }) => label)).toEqual(["Flags", "Flag templates", "Stale flags", "Audit trail", "Rollout schedules", "Ticket sync"]);
  // With none on, the rail is as it was.
  const without = railFor({ ...session, schedules: false }, []).find(({ heading }) => heading === "Release")!;
  expect(without.pages.map(({ label }) => label)).toEqual(["Flags", "Flag templates", "Stale flags"]);
});

it("offers the places in the palette with the pages, where their route is built", () => {
  const session = { role: "viewer", permissions: [], groups: null, own_flags: false, schedules: false, install_admin: false } as unknown as Session;
  const places = [{ to: "/p/$plugin", params: { plugin: "probe" }, label: "The probe plugin" }];
  const built = { "/flags": {}, "/p/$plugin": {} };
  expect(pagesFor(session, built, places).map(({ label }) => label)).toEqual(["Flags", "The probe plugin"]);
  expect(pagesFor(session, { "/flags": {} }, places).map(({ label }) => label)).toEqual(["Flags"]);
});

it("has no Plugin actions page", () => {
  expect(RAIL.flatMap(({ pages }) => pages).map(({ to }) => to)).not.toContain("/plugin-actions");
});
