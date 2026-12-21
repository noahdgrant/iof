import { expect, it } from "vitest";

import { addRow, draftOf, limitsOf, removeRow, rowsOf, sameLimits, setRow } from "../flags/limits.ts";
import { creates, gives, offOnly, serveOf, turnsOn, valueOf, type Template } from "./template.ts";

const template = (given: Partial<Template>): Template => ({
  name: "t",
  created_at: 0,
  description: "",
  limits: { firmware: [], hardware: [] },
  owners: [],
  fields: {},
  settings: { all_devices: null, groups: {} },
  attachments: [],
  ...given,
});

it("says what a template gives, part by part, and nothing for an empty one", () => {
  expect(gives(template({}))).toEqual([]);
  const full = template({
    description: "Behind a ticket",
    limits: { firmware: [{ min: "2.0.0" }], hardware: ["B"] },
    owners: [
      { kind: "team", id: 1, name: "radio" },
      { kind: "key", id: 4, name: "" },
    ],
    fields: { ticket: "UI-12" },
    settings: { all_devices: "25%", groups: { beta: "on" } },
  });
  expect(gives(full)).toEqual([
    "Description: Behind a ticket",
    "Limits: firmware 2.0.0 and later; hardware B",
    "Owners: radio, key 4, which is gone",
    "Flag fields: ticket=UI-12",
    "All devices: 25%",
    "Group beta: on",
  ]);
});

it("asks the hooks only of a template that turns a device on", () => {
  expect(turnsOn(template({ settings: { all_devices: "off", groups: { beta: "0%" } } }))).toBe(false);
  expect(turnsOn(template({ settings: { all_devices: null, groups: { beta: "1%" } } }))).toBe(true);
  expect(turnsOn(template({ settings: { all_devices: "on", groups: {} } }))).toBe(true);
});

it("holds a setting as the form shows it, and gives none while a share is not whole", () => {
  for (const value of ["on", "off", "40%"]) expect(valueOf(serveOf(value))).toBe(value);
  expect(valueOf(serveOf(null))).toBe(null);
  expect(valueOf({ serve: "percent", share: "4.5" })).toBe(undefined);
  expect(valueOf({ serve: "percent", share: "101" })).toBe(undefined);
});

it("counts the devices a new flag turns on, or says who may know", () => {
  const effect = (turns_on: number) => ({
    turns_on,
    turns_off: 0,
    reverted: 0,
    on_trial: 0,
    not_yet_reported: 0,
    declaring: 0,
    versions: [],
    kept_off_now: [],
    kept_off_after: [],
  });
  expect(creates(effect(0))).toBe("Turns it on for none of the devices that have declared it so far.");
  expect(creates(effect(1))).toBe("Turns it on for 1 device that has declared it so far, at its next check-in.");
  expect(creates(effect(1200))).toBe("Turns it on for 1,200 devices that have declared it so far, at their next check-in.");
  expect(creates(undefined)).toContain("who may read devices");
});

it("offers to apply a change that only sets settings off or narrows the limits, and no other", () => {
  const before = template({ limits: { firmware: [{ min: "1.0.0" }], hardware: [] }, settings: { all_devices: null, groups: { beta: "on" } } });
  const after = (given: Partial<Template>) => ({ ...before, ...given });
  const vip = { all_devices: null, groups: { beta: "on", vip: "off" } };
  expect(offOnly(before, after({ settings: vip }))).toEqual({ offs: ["vip"] });
  expect(offOnly(before, after({ settings: { all_devices: "off", groups: { beta: "off" } } }))).toEqual({ offs: [null, "beta"] });
  const narrower = { firmware: [{ min: "2.0.0" }], hardware: [] };
  expect(offOnly(before, after({ limits: narrower }))).toEqual({ offs: [], limits: narrower });
  expect(offOnly(before, after({ settings: vip, limits: narrower }))).toEqual({ offs: ["vip"], limits: narrower });
  // Nothing to apply, or something that can turn a device on.
  expect(offOnly(before, after({ description: "Quieter" }))).toBeUndefined();
  expect(offOnly(before, after({ settings: { all_devices: null, groups: { beta: "on", vip: "on" } } }))).toBeUndefined();
  expect(offOnly(before, after({ settings: { all_devices: null, groups: { beta: "50%" } } }))).toBeUndefined();
  expect(offOnly(before, after({ settings: { all_devices: null, groups: {} } }))).toBeUndefined();
  expect(offOnly(before, after({ settings: { ...vip, all_devices: "10%" } }))).toBeUndefined();
  expect(offOnly(before, after({ limits: { firmware: [], hardware: [] } }))).toBeUndefined();
});

it("gives its hardware revisions to the form as rows, and takes them back the same", () => {
  const limits = { firmware: [{ min: "2.0.0" }], hardware: ["B", "C"] };
  const drafts = limits.firmware.map(draftOf);
  const rows = rowsOf(template({ limits }).limits);
  expect(rows).toEqual(["B", "C"]);
  expect(sameLimits(limitsOf(drafts, rows)!, limits)).toBe(true);
  expect(limitsOf(drafts, removeRow(setRow(addRow(rows), 2, "D"), 0))).toEqual({ ...limits, hardware: ["C", "D"] });
  expect(rowsOf(template({}).limits)).toEqual([]);
});
