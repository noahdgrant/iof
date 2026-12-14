import { expect, it } from "vitest";

import { isOn, onFor, targeting, type Flag, rolledOut } from "./describe.ts";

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
  expect(onFor(set)).toBe("All devices: 25% (1 of 4 in), Group lab, Device sensor-1");
  expect(isOn(set)).toBe(true);
});

it("names the targets set to off as exceptions to those it is on for", () => {
  const set = flag({ all_devices: "on", groups: { field: "off" }, devices: { "sensor-1": "off" } });
  expect(onFor(set)).toBe("All devices; except Group field, Device sensor-1");
});

it.each(["off", "0%"])("is on for no devices when its only setting is %s", (value) => {
  expect(onFor(flag({ all_devices: value }))).toBe("No devices");
  expect(isOn(flag({ all_devices: value }))).toBe(false);
});

it.each([
  { killed: { by: "seed", at: 1 } },
  { state: "retired" },
] as Partial<Flag>[])("is on for no devices, whatever is set, when %o", (rest) => {
  expect(onFor(flag({ all_devices: "on" }, rest))).toBe("No devices");
  expect(isOn(flag({ all_devices: "on" }, rest))).toBe(false);
});

const counted = (on_for: number, confirmed: number, reverted = 0) => ({ on_for, confirmed, reverted: { devices: reverted } });

it.each(["on", "100%"])("is rolled out once all devices have %s and each has confirmed it", (value) => {
  expect(rolledOut(flag({ all_devices: value }), counted(3, 3))).toBe(true);
});

it.each([
  ["a device is yet to confirm it", flag({ all_devices: "on" }), counted(3, 2)],
  ["a device reverted it", flag({ all_devices: "on" }), counted(3, 3, 1)],
  ["no device has it", flag({ all_devices: "on" }), counted(0, 0)],
  ["only a group has it", flag({ groups: { lab: "on" } }), counted(3, 3)],
  ["a group is left out", flag({ all_devices: "on", groups: { lab: "off" } }), counted(3, 3)],
  ["it is closed", flag({ all_devices: "on" }, { state: "made_default" }), counted(3, 3)],
])("is not rolled out when %s", (_, subject, counts) => {
  expect(rolledOut(subject, counts)).toBe(false);
});

it("says what older firmware gets from a closed flag, whatever is set", () => {
  const kept = flag({ all_devices: "off" }, { state: "made_default", killed: null });
  expect(targeting(kept)).toBe("Older firmware gets it on");
  expect(isOn(kept)).toBe(true);
  const dropped = flag({ all_devices: "on" }, { state: "retired", killed: null });
  expect(targeting(dropped)).toBe("Older firmware gets it off");
});
