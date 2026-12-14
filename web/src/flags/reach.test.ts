import { expect, it } from "vitest";

import { reaches, shareTyped, takesIn } from "./reach.ts";

it("says how many devices a change reaches", () => {
  expect(reaches({ reach: "all_devices", devices: 12480 })).toBe("Reaches 12,480 devices at their next check-in.");
  expect(reaches({ reach: "device", devices: 1 })).toBe("Reaches 1 device at its next check-in.");
  expect(reaches({ reach: "group", devices: 0 })).toBe("Reaches no devices.");
});

it("names those it reaches for a person who may not count them", () => {
  expect(reaches({ reach: "group" })).toBe("Reaches every device in the group at its next check-in.");
  expect(takesIn({ reach: "all_devices" }, 25)).toBe("Reaches every device at its next check-in.");
});

it("says how many a share takes in, where on and off are all and none", () => {
  expect(takesIn({ reach: "all_devices", devices: 40, in: 9 }, 25)).toBe("Takes in 9 of 40 devices at their next check-in.");
  expect(takesIn({ reach: "all_devices", devices: 40 }, 100)).toBe("Takes in 40 of 40 devices at their next check-in.");
  expect(takesIn({ reach: "all_devices", devices: 40 }, 0)).toBe("Takes in 0 of 40 devices at their next check-in.");
});

it("takes whole shares from 0 to 100, as the server does", () => {
  expect(["0", "25", "100"].map(shareTyped)).toEqual([0, 25, 100]);
  for (const typed of ["", " ", "2.5", "-1", "101", "ten"]) expect(shareTyped(typed)).toBeUndefined();
});
