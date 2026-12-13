import { expect, it } from "vitest";

import { parseSearch, stringifySearch } from "./url.ts";

it("reads each parameter as text", () => {
  expect(parseSearch("?q=1&state=active&owner=key%3A2")).toEqual({ q: "1", state: "active", owner: "key:2" });
});

it("writes what is set, and nothing for what is not", () => {
  expect(stringifySearch({ q: "a b", state: "", sort: undefined, owner: "key:2" })).toBe("?q=a+b&owner=key%3A2");
  expect(stringifySearch({})).toBe("");
});
