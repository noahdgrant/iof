import { expect, it } from "vitest";

import { healthWords } from "./health.ts";

const said = (on_for: number, turning_off: number, reverted: number) =>
  healthWords({ on_for, turning_off, reverted: { devices: reverted } });

it("says how many devices it is on for, or how many reverted it", () => {
  expect(said(0, 0, 0)).toBe("0 devices");
  expect(said(1, 0, 0)).toBe("1 device");
  expect(said(4, 0, 2)).toBe("2 reverted");
});

it("says how many devices still run a flag turned off", () => {
  expect(said(0, 12, 0)).toBe("12 still on");
  expect(said(0, 12, 3)).toBe("12 still on");
  expect(said(5, 2, 0)).toBe("5 devices, 2 turning off");
});
