import { expect, it } from "vitest";

import { devicesQuery, devicesSearch, filtered } from "./search.ts";

it("keeps what the list takes", () => {
  const given = {
    project: "p",
    q: "pump",
    health: "reverted",
    firmware: "1.4.0",
    hardware: "rev-b",
    group: "lab",
    field: "site=oslo=north",
    sort: "-last_check_in",
    cursor: "abc",
  };
  expect(devicesSearch(given)).toEqual(given);
});

it("drops what the API would refuse", () => {
  const search = devicesSearch({ health: "well", field: "site", sort: "size", firmware: "", other: "1" });
  expect(Object.values(search).filter((value) => value !== undefined)).toEqual([]);
  expect(devicesSearch({ field: "site=" }).field).toBeUndefined();
});

it("always asks for one page", () => {
  expect(devicesQuery({})).toMatchObject({ limit: 50 });
  expect(devicesQuery({ project: "p", group: "lab" })).toMatchObject({ limit: 50, group: "lab" });
  expect(devicesQuery({ project: "p" })).not.toHaveProperty("project");
});

it("knows a list that is cut down from the whole", () => {
  expect(filtered({ project: "p", sort: "-id", cursor: "abc" })).toBe(false);
  expect(filtered({ hardware: "rev-b" })).toBe(true);
});
