import { expect, it } from "vitest";

import { devicesQuery, devicesSearch, filtered } from "./search.ts";

it("keeps what the list takes", () => {
  const given = {
    project: "p",
    q: "pump",
    health: "reverted",
    firmware: ["1.4.0", "1.5.0"],
    hardware: ["rev-b"],
    where: ["site!=oslo", "firmware.version<2.1"],
    silent_for: "7d",
    seen_within: "30d",
    group: "lab",
    flag: "dark-mode",
    state: "reverted",
    sort: "-last_check_in",
    cursor: "abc",
  };
  expect(devicesSearch(given)).toEqual(given);
});

it("drops what the API would refuse", () => {
  const search = devicesSearch({ health: "well", field: "site=oslo", sort: "size", firmware: "", other: "1" });
  expect(Object.values(search).filter((value) => value !== undefined)).toEqual([]);
  expect(devicesSearch({ firmware: [], hardware: ["", 1], where: "" })).toMatchObject({ firmware: undefined, hardware: undefined, where: undefined });
  expect(devicesSearch({ flag: "dark-mode", state: "sick" })).toMatchObject({ flag: "dark-mode", state: undefined });
  for (const duration of ["7", "0d", "-1d", "1.5h", "7w", "d"]) {
    expect(devicesSearch({ silent_for: duration, seen_within: duration })).toMatchObject({ silent_for: undefined, seen_within: undefined });
  }
  // A state with no flag is one the server would refuse.
  expect(devicesSearch({ state: "reverted" }).state).toBeUndefined();
});

it("asks for one flag's devices in one state", () => {
  expect(devicesQuery({ flag: "dark-mode", state: "reverted" })).toMatchObject({ flag: "dark-mode", state: "reverted" });
});

it("asks for the devices silent or seen since a time counted from now", () => {
  const now = 1_000_000_000_000;
  expect(devicesQuery({ silent_for: "7d" }, now)).toMatchObject({ checked_in_before: now - 7 * 86_400_000, checked_in_after: undefined });
  expect(devicesQuery({ seen_within: "2h" }, now)).toMatchObject({ checked_in_before: undefined, checked_in_after: now - 7_200_000 });
  expect(devicesQuery({ seen_within: "30m" }, now)).toMatchObject({ checked_in_after: now - 1_800_000 });
  // The API reads no number as long as this one would be.
  expect(devicesQuery({ silent_for: `${"9".repeat(40)}d` }, now)).toMatchObject({ checked_in_before: 0 });
});

it("reads a value given alone as a list of one, and one given twice once", () => {
  expect(devicesSearch({ firmware: "1.4.0", where: ["site=oslo", "site=oslo"] })).toMatchObject({ firmware: ["1.4.0"], where: ["site=oslo"] });
  expect(filtered({ where: ["site=oslo"] })).toBe(true);
});

it("always asks for one page", () => {
  expect(devicesQuery({})).toMatchObject({ limit: 50 });
  expect(devicesQuery({ project: "p", group: "lab" })).toMatchObject({ limit: 50, group: "lab" });
  expect(devicesQuery({ project: "p" })).not.toHaveProperty("project");
});

it("knows a list that is cut down from the whole", () => {
  expect(filtered({ project: "p", sort: "-id", cursor: "abc" })).toBe(false);
  expect(filtered({ hardware: ["rev-b"] })).toBe(true);
  expect(filtered({ silent_for: "7d" })).toBe(true);
  expect(filtered({ seen_within: "1h" })).toBe(true);
  expect(filtered({ flag: "dark-mode", state: "reverted" })).toBe(true);
});
