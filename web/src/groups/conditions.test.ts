import { describe, expect, it } from "vitest";

import { conditionIn, conditionOf, conditionsOf, conditionWords, draftOf, lineOf, opsOf, type Condition } from "./conditions.ts";

const EACH: [Condition, string][] = [
  [{ field: "site", op: "equals", value: "oslo" }, "site is oslo"],
  [{ field: "site", op: "not_equals", value: "oslo" }, "site is not oslo"],
  [{ field: "site", op: "in", values: ["oslo", "bergen"] }, "site is one of oslo, bergen"],
  [{ field: "site", op: "not_in", values: ["oslo", "bergen"] }, "site is none of oslo, bergen"],
  [{ field: "vin", op: "starts_with", values: ["1FT"] }, "vin starts with 1FT"],
  [{ field: "database", op: "starts_with", values: ["ups_", "ups%"] }, "database starts with one of ups_, ups%"],
  [{ field: "modem", op: "at_least", value: "2.0.0" }, "modem is at least 2.0.0"],
  [{ field: "firmware.version", op: "below", value: "2.0.0" }, "firmware is below 2.0.0"],
  [{ field: "modem", op: "range", min: "1.0.0", max: "2.0.0" }, "modem is from 1.0.0 to 2.0.0"],
];

describe.each(EACH)("a condition", (condition, words) => {
  it(`reads as "${words}"`, () => expect(conditionWords(condition)).toBe(words));
  it(`comes back from its line: ${words}`, () => expect(conditionIn(lineOf(condition))).toEqual(condition));
  it(`comes out of its form as it went in: ${words}`, () => expect(conditionOf(draftOf(condition))).toEqual(condition));
});

it("is no condition while a part is missing", () => {
  expect(conditionOf({ field: "", op: "equals", value: "oslo", max: "" })).toBeUndefined();
  expect(conditionOf({ field: "site", op: "equals", value: "", max: "" })).toBeUndefined();
  expect(conditionOf({ field: "site", op: "in", value: " , ", max: "" })).toBeUndefined();
  expect(conditionOf({ field: "vin", op: "starts_with", value: ",", max: "" })).toBeUndefined();
  expect(conditionOf({ field: "modem", op: "range", value: "1.0.0", max: "" })).toBeUndefined();
});

it("is written on one line as the server reads it", () => {
  expect(EACH.map(([condition]) => lineOf(condition))).toEqual([
    "site=oslo",
    "site!=oslo",
    "site in oslo,bergen",
    "site not in oslo,bergen",
    "vin^=1FT",
    "database^=ups_,ups%",
    "modem>=2.0.0",
    "firmware.version<2.0.0",
    "modem range 1.0.0..2.0.0",
  ]);
  // Only the first sign parts the field from the value.
  expect(conditionIn("site=a!=b")).toEqual({ field: "site", op: "equals", value: "a!=b" });
});

it("reads no condition from a line that says none", () => {
  for (const line of ["", "site", "=oslo", "site=", "site ~ oslo", "modem range 1.0.0"]) expect(conditionIn(line)).toBeUndefined();
});

it("compares only versions, and firmware no other way", () => {
  expect(opsOf("site", ["modem"])).not.toContain("at_least");
  expect(opsOf("modem", ["modem"])).toContain("at_least");
  expect(opsOf("modem", ["modem"])).toContain("equals");
  expect(opsOf("firmware.version", [])).toEqual(["at_least", "below", "range"]);
  expect(opsOf("vin", [])).toContain("starts_with");
});

it("reads a group's conditions from either form of the API's answer", () => {
  const group = { name: "north", created_at: 1, devices: [] };
  expect(conditionsOf(group)).toEqual([]);
  expect(conditionsOf({ ...group, match: { site: "oslo" } })).toEqual([{ field: "site", op: "equals", value: "oslo" }]);
  expect(conditionsOf({ ...group, conditions: [EACH[1]![0]], any: true })).toEqual([EACH[1]![0]]);
});
