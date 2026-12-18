import { describe, expect, it } from "vitest";

import { addRow, BLANK, draftOf, hardwareTwice, limitsOf, limitWords, removeRow, rowsOf, sameLimits, setRow } from "./limits.ts";

describe.each([
  [{ exact: "2.0.0-rc.1" }, "2.0.0-rc.1"],
  [{ min: "1.4.0" }, "1.4.0 and later"],
  [{ max: "1.9.0" }, "up to 1.9.0"],
  [{ min: "1.4.0", max: "1.9.0" }, "1.4.0 to 1.9.0"],
  [{ min: "38.30", max: "38.40.1.2" }, "38.30 to 38.40.1.2"],
])("a firmware limit", (limit, words) => {
  it(`reads as "${words}"`, () => expect(limitWords(limit)).toBe(words));
  it(`comes out of its form as it went in: ${words}`, () =>
    expect(limitsOf([draftOf(limit)], [])).toEqual({ firmware: [limit], hardware: [] }));
});

it("is no limit while a row is empty", () => {
  expect(limitsOf([BLANK], ["rev-b"])).toBeUndefined();
  expect(limitsOf([{ ...BLANK, kind: "range", exact: "1.0.0" }], [])).toBeUndefined();
});

it("takes a row for each hardware revision, and no rows as no limit", () => {
  expect(limitsOf([], [" rev-b ", "rev-c"])).toEqual({ firmware: [], hardware: ["rev-b", "rev-c"] });
  expect(limitsOf([], [])).toEqual({ firmware: [], hardware: [] });
});

it("drops an empty hardware row when saved", () => {
  expect(limitsOf([], ["rev-b", "", "   "])).toEqual({ firmware: [], hardware: ["rev-b"] });
});

it("refuses a hardware revision given twice, naming it", () => {
  expect(hardwareTwice(["rev-b", " rev-c", "rev-c "])).toBe("rev-c");
  expect(hardwareTwice(["rev-b", "", ""])).toBeUndefined();
  expect(limitsOf([], ["rev-b", "rev-b"])).toBeUndefined();
});

it("sets, adds and removes hardware rows, saving the limits as before", () => {
  const before = { firmware: [{ min: "1.0.0" }], hardware: ["rev-a", "rev-b"] };
  let rows = rowsOf(before);
  expect(rows).toEqual(["rev-a", "rev-b"]);
  expect(sameLimits(limitsOf(before.firmware.map(draftOf), rows)!, before)).toBe(true);
  rows = addRow(rows);
  expect(rows).toEqual(["rev-a", "rev-b", ""]);
  rows = setRow(rows, 2, "rev-c");
  rows = removeRow(rows, 0);
  expect(limitsOf([], rows)).toEqual({ firmware: [], hardware: ["rev-b", "rev-c"] });
  expect(limitsOf([], removeRow(removeRow(rows, 0), 0))).toEqual({ firmware: [], hardware: [] });
  expect(rowsOf({})).toEqual([]);
});

it("knows limits that say the same", () => {
  const limits = { firmware: [{ min: "1.0.0", max: "2.0.0" }, { exact: "3.0.0" }], hardware: ["b", "c"] };
  expect(sameLimits(limits, { firmware: [{ exact: "3.0.0" }, { max: "2.0.0", min: "1.0.0" }], hardware: ["c", "b"] })).toBe(true);
  expect(sameLimits(limits, { ...limits, hardware: ["b"] })).toBe(false);
  expect(sameLimits({}, { firmware: [], hardware: [] })).toBe(true);
});
