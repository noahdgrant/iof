import { expect, it } from "vitest";

import { isOn, onFor, targeting, type Flag, rolledOut, sameRules, status } from "./describe.ts";

const flag = (settings: Partial<Flag["settings"]>, rest: Partial<Flag> = {}) =>
  ({ state: "active", ...rest, settings: { all_devices: null, groups: {}, devices: {}, ...settings } }) as Flag;

it("is on for no devices with no setting", () => {
  expect(onFor(flag({}))).toBe("No devices");
  expect(isOn(flag({}))).toBe(false);
});

it("names each target it is on for, with the count of a percentage", () => {
  const set = flag(
    { all_devices: "25%", groups: { lab: "on" }, devices: { "sensor-1": "on" } },
    { rollouts: { all_devices: { in: 1, devices: 4 }, groups: {} } },
  );
  expect(onFor(set)).toBe("All devices: about 25%, picks 1 of 4 remaining IoF knows now, Group lab, Device sensor-1");
  expect(isOn(set)).toBe(true);
});

it("names the targets set to off as exceptions to those it is on for", () => {
  const set = flag({ all_devices: "on", groups: { field: "off" }, devices: { "sensor-1": "off" } });
  expect(onFor(set)).toBe("All devices; except Group field, Device sensor-1");
});

it("shows a group at 0% as a percentage, not as an exception, since it leaves its devices to their other groups", () => {
  const set = flag({ all_devices: "on", groups: { beta: "0%", field: "off" } });
  expect(onFor(set)).toBe("All devices, Group beta: 0%; except Group field");
  expect(targeting(set)).toBe("All devices, beta at 0%, not field");
  expect(targeting(flag({ groups: { beta: "0%", lab: "on" } }))).toBe("lab, beta at 0%");
  expect(onFor(flag({ groups: { beta: "0%" } }))).toBe("No devices");
  expect(isOn(flag({ groups: { beta: "0%" } }))).toBe(false);
});

it.each(["off", "0%"])("is on for no devices when its only setting is %s", (value) => {
  expect(onFor(flag({ all_devices: value }))).toBe("No devices");
  expect(isOn(flag({ all_devices: value }))).toBe(false);
});

it.each([
  { disabled: { by: "seed", at: 1 } },
  { state: "dropped" },
] as Partial<Flag>[])("is on for no devices, whatever is set, when %o", (rest) => {
  expect(onFor(flag({ all_devices: "on" }, rest))).toBe("No devices");
  expect(isOn(flag({ all_devices: "on" }, rest))).toBe(false);
});

const counted = (on_for: number, rest: { confirmed?: number; on_trial?: number; not_yet_reported?: number; reverted?: number } = {}) => ({
  on_for,
  confirmed: on_for,
  on_trial: 0,
  not_yet_reported: 0,
  ...rest,
  reverted: { devices: rest.reverted ?? 0 },
});

it.each(["on", "100%"])("is rolled out once all devices have %s and each has confirmed it", (value) => {
  expect(rolledOut(flag({ all_devices: value }), counted(3))).toBe(true);
});

it("is rolled out although a device the limits now leave out confirmed it before", () => {
  expect(rolledOut(flag({ all_devices: "on" }), counted(3, { confirmed: 4 }))).toBe(true);
});

it.each([
  ["a device is on trial", flag({ all_devices: "on" }), counted(3, { confirmed: 2, on_trial: 1 })],
  // The one that confirmed it is one the limits now leave out.
  ["as many confirmed it as have it, but not the same ones", flag({ all_devices: "on" }), counted(1, { not_yet_reported: 1 })],
  ["a device reverted it", flag({ all_devices: "on" }), counted(3, { reverted: 1 })],
  ["no device has it", flag({ all_devices: "on" }), counted(0)],
  ["only a group has it", flag({ groups: { lab: "on" } }), counted(3)],
  ["a group is left out", flag({ all_devices: "on", groups: { lab: "off" } }), counted(3)],
  ["it is frozen", flag({ all_devices: "on" }, { frozen: { by: "ada", at: 1 } }), counted(3)],
  ["it is closed", flag({ all_devices: "on" }, { state: "kept" }), counted(3)],
])("is not rolled out when %s", (_, subject, counts) => {
  expect(rolledOut(subject, counts)).toBe(false);
});

it("says what older firmware gets from a closed flag, whatever is set", () => {
  const kept = flag({ all_devices: "off" }, { state: "kept", disabled: null });
  expect(targeting(kept)).toBe("Older firmware gets it on");
  expect(isOn(kept)).toBe(true);
  const dropped = flag({ all_devices: "on" }, { state: "dropped", disabled: null });
  expect(targeting(dropped)).toBe("Older firmware gets it off");
});

it("says that a frozen flag is on for the devices that had it, whatever is set", () => {
  const frozen = { by: "ada", at: 1 };
  for (const all_devices of ["on", "50%", "off", null]) {
    const held = flag({ all_devices }, { frozen });
    expect(status(held)).toBe("Frozen");
    expect(targeting(held)).toBe("Only devices that had it");
    expect(onFor(held)).toBe("Only devices that had it");
    expect(isOn(held)).toBe(true);
  }
  expect(status(flag({ all_devices: "on" }, { frozen, disabled: frozen }))).toBe("Disabled");
  expect(isOn(flag({ all_devices: "on" }, { frozen, disabled: frozen }))).toBe(false);
});

it("has the same rules until its settings, limits, state or switch change", () => {
  const before = flag({ all_devices: "50%" });
  expect(sameRules(before, flag({ all_devices: "50%" }, { description: "Another" }))).toBe(true);
  expect(sameRules(before, flag({ all_devices: "on" }))).toBe(false);
  expect(sameRules(before, flag({ all_devices: "50%", groups: { lab: "on" } }))).toBe(false);
  expect(sameRules(before, flag({ all_devices: "50%" }, { state: "kept" }))).toBe(false);
  expect(sameRules(before, flag({ all_devices: "50%" }, { frozen: { by: "ada", at: 1 } }))).toBe(false);
  expect(sameRules(before, flag({ all_devices: "50%" }, { disabled: { by: "ada", at: 1 } }))).toBe(false);
  expect(sameRules(before, flag({ all_devices: "50%" }, { limits: { firmware: [], hardware: ["A"] } }))).toBe(false);
});
