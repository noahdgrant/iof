import { expect, it } from "vitest";

import { CRITERIA, isDefined, keep, reasons, recalled, staleQuery, staleSearch, versionsOf, wrong, type StaleFlag } from "./criteria.ts";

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

it("measures each state by the days given for it", () => {
  expect(staleQuery(staleSearch({ active: "90", kept: "30", dropped: "0" }))).toMatchObject({ active_days: 90, kept_days: 30, dropped_days: 0 });
});

it("gives a reason for each criterion a flag meets", () => {
  const search = staleSearch({ active: "90", kept: "30", least: "100", version: "2.0.0" });
  expect(reasons(flag({ stale: ["age", "on_at_least"] }), search)).toEqual(["Active 90 days or more", "On at least 100%"]);
  expect(reasons(flag({ state: "kept", stale: ["age", "not_declared_from"] }), search)).toEqual([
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

it("keeps the criteria last given for each project, and forgets them once none are", () => {
  const held = new Map<string, string>();
  const storage = {
    getItem: (key: string) => held.get(key) ?? null,
    setItem: (key: string, value: string) => void held.set(key, value),
    removeItem: (key: string) => void held.delete(key),
  };
  keep(storage, staleSearch({ project: "lab", active: "90", version: "2.0.0", show: "all" }));
  keep(storage, staleSearch({ least: "50" }));
  expect(recalled(storage, "lab")).toEqual(staleSearch({ active: "90", version: "2.0.0" }));
  expect(recalled(storage, undefined)).toEqual(staleSearch({ least: "50" }));
  expect(recalled(storage, "other")).toBeUndefined();

  keep(storage, staleSearch({ project: "lab", show: "all" }));
  expect(recalled(storage, "lab")).toBeUndefined();
  held.set("iof-stale-criteria:default", "not JSON");
  expect(recalled(storage, undefined)).toBeUndefined();
});
