import { expect, it } from "vitest";

import { keptOff } from "./kept-off.ts";

const group = (name: string, devices: number, setting = "off") => ({ by: "group" as const, group: name, setting, devices });

it("names the groups set off that keep the devices off now, the most first", () => {
  const kept = [group("vip-devices", 41), group("protected-channels", 22), { by: "no_setting" as const, devices: 30 }];
  expect(keptOff("on", 93, kept)).toBe(
    "Turns it on for 93 devices, including 41 in vip-devices and 22 in protected-channels, which are set off, and 30 with no setting.",
  );
  expect(keptOff("on", 41, [group("vip-devices", 41)])).toBe("Turns it on for 41 devices, including 41 in vip-devices, which is set off.");
});

it("says what each other kind of setting keeps off", () => {
  const kept = [
    { by: "device" as const, devices: 5 },
    group("slow", 4, "10%"),
    { by: "missing_field" as const, devices: 3 },
    { by: "all_devices" as const, devices: 2 },
    { by: "not_offered" as const, devices: 1 },
  ];
  expect(keptOff("off", 15, kept)).toBe(
    "Turns it off for 15 devices, including 5 by their own setting, 4 that slow's 10% leaves out, 3 with no value for a field that must be known, 2 by the setting for all devices, and 1 its limits, disabling or a revert keep off.",
  );
});

it("says nothing more of a flag closed as dropped or frozen, which the move names already", () => {
  expect(keptOff("on", 1, [{ by: "dropped", devices: 1 }])).toBeUndefined();
  expect(keptOff("on", 1, [{ by: "frozen", devices: 1 }])).toBeUndefined();
  expect(keptOff("on", 0, [])).toBeUndefined();
});
