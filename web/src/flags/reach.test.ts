import { expect, it } from "vitest";

import { does, picks, retries, shareTyped } from "./reach.ts";

const effect = (turns_on: number, turns_off: number) => ({
  turns_on,
  turns_off,
  reverted: 0,
  on_trial: 0,
  not_yet_reported: 0,
  declaring: 0,
  versions: [],
  kept_off_now: [],
  kept_off_after: [],
});

it("says how many devices a change turns on and off, not how many it is about", () => {
  expect(does({ reach: "group", devices: 43, effect: effect(0, 0) })).toBe("No device changes at its next check-in.");
  expect(does({ reach: "all_devices", devices: 80, effect: effect(12480, 0) })).toBe("Turns it on for 12,480 devices and off for none at their next check-in.");
  expect(does({ reach: "group", devices: 17, effect: effect(0, 1) })).toBe("Turns it off for 1 device and on for none at its next check-in.");
  expect(does({ reach: "all_devices", devices: 80, effect: effect(3, 2) })).toBe("Turns it on for 3 devices and off for 2 devices at their next check-in.");
});

it("names those it reaches for a person who may not count them", () => {
  expect(does({ reach: "group" })).toBe(
    "Reaches every device in the group at its next check-in. How many it turns on and off is shown to those who may read devices.",
  );
});

it("says how many devices a retry puts on trial again", () => {
  expect(retries({ reach: "reverted", devices: 2 })).toBe("Turns it on trial again for 2 devices at their next check-in.");
  expect(retries({ reach: "device", devices: 0 })).toBe("No device reverted it, so this retries none.");
  expect(retries({ reach: "reverted" })).toBe("Reaches every device that reverted it at its next check-in.");
});

it("gives a percentage's picks as a number of today's devices and a share of those to come", () => {
  expect(picks({ in: 4, devices: 60 }, 10, false)).toBe("Picks 4 of the 60 remaining devices IoF knows now. About 10% of devices that check in later get it.");
  expect(picks({ in: 3, devices: 3 }, 100, false)).toBe("Picks 3 of the 3 remaining devices IoF knows now. Every device that checks in later gets it.");
  expect(picks({ in: 1, devices: 1 }, 50, true)).toBe("Picks 1 of the 1 device in the group IoF knows now. About 50% of devices that check in later get it.");
});

it("takes whole shares from 0 to 100, as the server does", () => {
  expect(["0", "25", "100"].map(shareTyped)).toEqual([0, 25, 100]);
  for (const typed of ["", " ", "2.5", "-1", "101", "ten"]) expect(shareTyped(typed)).toBeUndefined();
});
