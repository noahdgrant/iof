import { expect, it } from "vitest";

import { parseSearch, stringifySearch } from "./url.ts";

it("reads each parameter as text", () => {
  expect(parseSearch("?q=1&state=active&owner=key%3A2")).toEqual({ q: "1", state: "active", owner: "key:2" });
});

it("reads and writes a list as a name given more than once", () => {
  expect(parseSearch("?firmware=1.0&firmware=2.0&q=a")).toEqual({ firmware: ["1.0", "2.0"], q: "a" });
  expect(stringifySearch({ firmware: ["1.0", "", "2.0"], where: [] })).toBe("?firmware=1.0&firmware=2.0");
});

it("writes what is set, and nothing for what is not", () => {
  expect(stringifySearch({ q: "a b", state: "", sort: undefined, owner: "key:2" })).toBe("?q=a+b&owner=key%3A2");
  expect(stringifySearch({})).toBe("");
});
