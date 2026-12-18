import { expect, it } from "vitest";

import { bars, blank, draftOf, grantOf, settingsOf, signedBy, state, supplies, uses, type Grant, type Plugin } from "./describe.ts";

const WHOLE: Grant = {
  projects: ["acme", "default"],
  role: "operator",
  groups: ["lab", "north"],
  own_flags: true,
  events: ["flag.disabled", "plugin"],
  storage_bytes: 65536,
  clock: true,
  hosts: ["api.example.net", "tickets.example.net:8443"],
  decision_hook: { on_no_answer: "deny" },
  field_source: { timeout_ms: 800, max_concurrent: 4 },
};
const NOTHING: Grant = {
  projects: [],
  role: null,
  groups: null,
  own_flags: false,
  events: [],
  storage_bytes: null,
  clock: false,
  hosts: [],
  decision_hook: null,
  field_source: null,
};

it("takes a grant through its form as it was", () => {
  for (const grant of [WHOLE, NOTHING]) expect(grantOf(draftOf(grant))).toEqual(grant);
});

it("drops the limits of a role with the role, which the server refuses without one", () => {
  expect(grantOf({ ...draftOf(WHOLE), role: "" })).toEqual({ ...WHOLE, role: null, groups: null, own_flags: false });
});

it("is no grant while a field source lacks either number, which have no default", () => {
  expect(grantOf({ ...draftOf(WHOLE), sourceTimeout: "" })).toBeUndefined();
  expect(grantOf({ ...draftOf(WHOLE), sourceConcurrent: "0" })).toBeUndefined();
  expect(grantOf({ ...draftOf(NOTHING), sourceTimeout: "x" })).toEqual(NOTHING);
});

it("says what a field source does at check-ins", () => {
  expect(supplies(WHOLE)).toBe("Asked for device field values at check-ins in acme, default, which wait up to 800 ms, with at most 4 at once");
  expect(supplies(NOTHING)).toBeUndefined();
});

it("is no grant while its storage is not a size", () => {
  expect(grantOf({ ...draftOf(WHOLE), storage: "some" })).toBeUndefined();
  expect(grantOf({ ...draftOf(WHOLE), storage: " " })?.storage_bytes).toBeNull();
});

it("is no grant while it is limited to groups and names none, which is not every device", () => {
  expect(grantOf({ ...draftOf(WHOLE), groups: "\n" })).toBeUndefined();
  expect(grantOf({ ...draftOf(WHOLE), groups: "", limited: false })?.groups).toBeNull();
});

it("gives only the settings that are filled in", () => {
  expect(settingsOf({ group: "lab", freeze: "", limit: "0" })).toEqual({ group: "lab", limit: "0" });
});

it("keeps a setting it was given that the plugin no longer describes out of the form", () => {
  const plugin = { settings: { old: "1", group: "lab" }, settings_schema: [{ name: "group", description: "", kind: "text" }, { name: "freeze", description: "", kind: "boolean" }] };
  expect(blank(plugin as unknown as Plugin)).toEqual({ group: "lab", freeze: "" });
});

it("says who signed a plugin", () => {
  expect(signedBy(null)).toEqual({ words: "Unsigned", kind: "warn" });
  expect(signedBy({ publisher: "acme", fingerprint: "ab", trusted: true })).toEqual({ words: "acme", kind: undefined });
  expect(signedBy({ publisher: "acme", fingerprint: "ab", trusted: false })).toEqual({ words: "acme, no longer trusted", kind: "crit" });
});

it("says a plugin's state", () => {
  expect(state({ state: "running" } as Plugin)).toEqual({ words: "Running", kind: "good" });
  expect(state({ state: "failed" } as Plugin)).toEqual({ words: "Failed", kind: "crit" });
  expect(state({ state: "off" } as Plugin)).toEqual({ words: "Off", kind: "neutral" });
});

it("says what a plugin's calls used of what each is held to, or that none has run", () => {
  const plugin = { memory_bytes: 64 << 20, call_timeout_ms: 500, used: { peak_memory_bytes: 1_245_184, slowest_call_ms: 12 } } as Plugin;
  expect(uses(plugin)).toEqual({ memory: "1.2 of 64 MiB", time: "12 of 500 ms" });
  expect(uses({ ...plugin, used: { peak_memory_bytes: 0, slowest_call_ms: 0 } })).toEqual({ memory: "Up to 64 MiB", time: "Up to 500 ms" });
  expect(uses({ ...plugin, memory_bytes: 1 << 20, used: { peak_memory_bytes: 512 << 10, slowest_call_ms: 1 } }).memory).toBe("512 KiB of 1 MiB");
});

it("says which changes a plugin holds up", () => {
  expect(bars(NOTHING)).toBeUndefined();
  expect(bars(WHOLE)).toBe("Asked before changes in acme, default, which are refused while it has failed");
  expect(bars({ ...WHOLE, decision_hook: { on_no_answer: "allow" } })).toBe("Asked before changes in acme, default, which are made while it has failed");
});
