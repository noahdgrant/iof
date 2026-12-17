import { expect, it } from "vitest";

import { healthWords } from "./health.ts";

const said = (on_for: number, turning_off: number, reverted: number, on_trial = 0) =>
  healthWords({ on_for, turning_off, on_trial, reverted: { devices: reverted } });

it("says how many devices it is on for", () => {
  expect(said(0, 0, 0)).toBe("0 devices");
  expect(said(1, 0, 0)).toBe("1 device");
});

it("says how many are on trial and how many reverted it beside how many it is on for", () => {
  expect(said(4, 0, 2)).toBe("4 devices · 2 reverted");
  expect(said(40, 0, 2, 3)).toBe("40 devices · 3 on trial · 2 reverted");
  expect(said(40, 0, 0, 3)).toBe("40 devices · 3 on trial");
});

it("says how many devices still run a flag turned off", () => {
  expect(said(0, 12, 0)).toBe("12 still on");
  expect(said(0, 12, 3)).toBe("12 still on · 3 reverted");
  expect(said(5, 2, 0)).toBe("5 devices · 2 turning off");
});
