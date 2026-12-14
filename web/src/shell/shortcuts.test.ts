import { describe, expect, it } from "vitest";

import { actionOf } from "./shortcuts.ts";

const press = (key: string, held: object = {}) => ({ key, ctrlKey: false, metaKey: false, altKey: false, ...held });
const free = { mac: false, busy: false, single: true };

it.each([
  ["/", "search"],
  ["j", "next"],
  ["J", "next"],
  ["k", "previous"],
  ["Escape", "back"],
  ["?", "shortcuts"],
  ["Enter", undefined],
  ["x", undefined],
])("%s asks for %s", (key, action) => {
  expect(actionOf(press(key), free)).toBe(action);
});

describe("Ctrl K, or Cmd K on a Mac,", () => {
  it("opens the palette from anywhere, with the single keys off too", () => {
    const where = { mac: false, busy: true, single: false };
    expect(actionOf(press("k", { ctrlKey: true }), where)).toBe("palette");
    expect(actionOf(press("k", { metaKey: true }), { ...where, mac: true })).toBe("palette");
  });

  it("is the one of the person's system", () => {
    expect(actionOf(press("k", { metaKey: true }), free)).toBeUndefined();
    expect(actionOf(press("k", { ctrlKey: true }), { ...free, mac: true })).toBeUndefined();
  });
});

it.each(["/", "j", "k", "Escape", "?"])("%s does nothing while the person types, with a modifier or once turned off", (key) => {
  expect(actionOf(press(key), { ...free, busy: true })).toBeUndefined();
  expect(actionOf(press(key), { ...free, single: false })).toBeUndefined();
  expect(actionOf(press(key, { metaKey: true }), free)).toBeUndefined();
  expect(actionOf(press(key, { altKey: true }), free)).toBeUndefined();
});
