import { expect, it } from "vitest";

import { fits, holds } from "./match.ts";

it("finds a name by part of it, and by several parts in any order", () => {
  expect(holds("change", "Change log")).toBe(true);
  expect(holds("LOG cha", "Change log")).toBe(true);
  expect(holds("change lag", "Change log")).toBe(false);
  expect(holds("", "Change log")).toBe(true);
});

it("finds a change of the page by any of its words", () => {
  expect(fits("", { label: "Turn off for all devices" })).toBe(true);
  expect(fits("all off", { label: "Turn off for all devices" })).toBe(true);
  expect(fits("all on now", { label: "Turn off for all devices" })).toBe(false);
});

it("finds one of many alike only by what it does", () => {
  const row = { label: "Disable", of: "fast-boot" };
  expect(fits("dis", row)).toBe(true);
  expect(fits("boot dis", row)).toBe(true);
  expect(fits("fast-boot", row)).toBe(false);
  expect(fits("dis new-ui", row)).toBe(false);
  expect(fits("", row)).toBe(false);
});
