import { expect, it } from "vitest";

import type { Session } from "../api/client.ts";
import { pagesFor, RAIL, railFor } from "./rail.ts";

it("shows the stale flags to those who may read devices, as the API does", () => {
  const stale = RAIL.flatMap(({ pages }) => pages).find(({ to }) => to === "/stale")!;
  const shown = (permissions: string[]) => stale.shown?.({ permissions } as Session) ?? true;
  expect(shown(["devices.read"])).toBe(true);
  expect(shown(["flags.create"])).toBe(false);
});

it("puts Standards first under Govern, for anyone with a level in the project and never for one without", () => {
  const govern = RAIL.find(({ heading }) => heading === "Govern")!;
  expect(govern.pages[0]).toMatchObject({ to: "/standards", label: "Standards" });
  const shown = (level: Session["level"]) => govern.pages[0]!.shown!({ level, permissions: [] } as unknown as Session);
  for (const level of ["project_admin", "member", "viewer"] as const) expect(shown(level)).toBe(true);
  expect(shown(null)).toBe(false);
});

it("shows the project settings to the project's admins alone", () => {
  const settings = RAIL.flatMap(({ pages }) => pages).find(({ to }) => to === "/project-settings")!;
  const shown = (level: Session["level"]) => settings.shown!({ level, permissions: [], system_admin: false } as unknown as Session);
  expect(shown("project_admin")).toBe(true);
  expect(shown("member")).toBe(false);
  expect(shown("viewer")).toBe(false);
});

it("puts Device fields before Groups, which are made from them", () => {
  const fleet = RAIL.find(({ heading }) => heading === "Fleet")!;
  expect(fleet.pages.map(({ label }) => label)).toEqual(["Devices", "Device fields", "Groups"]);
});

it("has no Roles page: the four levels are fixed", () => {
  expect(RAIL.flatMap(({ pages }) => pages).map(({ to }) => to)).not.toContain("/roles");
});

it("puts each plugin's place under Release after the built-in pages, among the plugins' own pages by title", () => {
  const session = { level: "project_admin", permissions: ["devices.read", "flag-templates.manage"], schedules: true } as unknown as Session;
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
  const session = { level: "viewer", permissions: [], schedules: false, system_admin: false } as unknown as Session;
  const places = [{ to: "/p/$plugin", params: { plugin: "probe" }, label: "The probe plugin" }];
  const built = { "/flags": {}, "/p/$plugin": {} };
  expect(pagesFor(session, built, places).map(({ label }) => label)).toEqual(["Flags", "The probe plugin"]);
  expect(pagesFor(session, { "/flags": {} }, places).map(({ label }) => label)).toEqual(["Flags"]);
});

it("has no Plugin actions page", () => {
  expect(RAIL.flatMap(({ pages }) => pages).map(({ to }) => to)).not.toContain("/plugin-actions");
});

it("puts the release notes under Help, after the docs, for anyone", () => {
  const help = RAIL.find(({ heading }) => heading === "Help")!;
  expect(help.pages.map(({ to, label }) => [to, label])).toEqual([
    ["/docs", "Docs"],
    ["/release-notes", "Release notes"],
  ]);
  expect(help.pages.every(({ shown }) => shown === undefined)).toBe(true);
});
