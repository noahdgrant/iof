import { expect, it } from "vitest";

import { flagsQuery, flagsSearch, sortedBy } from "./search.ts";

it("keeps what the list takes", () => {
  const given = { q: "boot", state: "deprecated", killed: "false", owner: "team:4", sort: "-name", cursor: "abc", project: "p" };
  expect(flagsSearch(given)).toEqual(given);
});

it("drops what the API would refuse", () => {
  const search = flagsSearch({ q: "", state: "gone", killed: "yes", owner: "team:x", sort: "size", other: "1" });
  expect(Object.values(search).filter((value) => value !== undefined)).toEqual([]);
});

it("always asks for one page", () => {
  expect(flagsQuery({ q: "boot" })).toMatchObject({ limit: 50, q: "boot" });
  expect(flagsQuery({})).toMatchObject({ limit: 50 });
});

it("turns a sort round when its heading is pressed again", () => {
  expect(sortedBy(undefined, "name")).toBe("-name");
  expect(sortedBy("-name", "name")).toBe("name");
  expect(sortedBy("name", "state")).toBe("state");
  expect(sortedBy("-state", "state")).toBe("state");
});
