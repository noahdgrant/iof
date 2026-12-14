import { expect, it } from "vitest";

import { CRITERIA, isDefined, reasons, staleQuery, staleSearch, versionsOf, wrong, type StaleFlag } from "./criteria.ts";

const flag = (given: Partial<StaleFlag>) => ({ state: "active", stale: [], versions: [], ...given }) as unknown as StaleFlag;

it("asks for no criterion that was not given", () => {
  const search = staleSearch({ least: "", show: "all" });
  expect(isDefined(search)).toBe(false);
  expect(Object.values(staleQuery(search)).filter((value) => value !== undefined)).toEqual([]);
});

it("says which criteria are not whole numbers, and measures no other way for them", () => {
  const search = staleSearch({ active: "1.5", kept: "-5", dropped: "30", least: "101", most: "100", version: "1.5.0" });
  expect(CRITERIA.filter((name) => wrong(name, search[name]))).toEqual(["active", "kept", "least"]);
  expect(wrong("active", "1.5")).toBe("“1.5” is not a whole number.");
  expect(wrong("least", "101")).toBe("“101” is not a whole number from 0 to 100.");
});

it("measures a flag the server has as deprecated as an active one", () => {
  expect(staleQuery(staleSearch({ active: "90" }))).toMatchObject({ active_days: 90, deprecated_days: 90 });
});

it("gives a reason for each criterion a flag meets", () => {
  const search = staleSearch({ active: "90", kept: "30", least: "100", version: "2.0.0" });
  expect(reasons(flag({ stale: ["age", "on_at_least"] }), search)).toEqual(["Active 90 days or more", "On at least 100%"]);
  expect(reasons(flag({ state: "made_default", stale: ["age", "not_declared_from"] }), search)).toEqual([
    "Closed 30 days or more",
    "Not in 2.0.0 or later",
  ]);
});

it("lists the firmware that declares it, the most used first", () => {
  const versions = [
    { firmware_version: "1.0.0", devices: 2 },
    { firmware_version: null, devices: 1 },
    { firmware_version: "1.4.0", devices: 30 },
  ];
  expect(versionsOf(flag({ versions }))).toBe("1.4.0 (30), 1.0.0 (2), unknown (1)");
});
