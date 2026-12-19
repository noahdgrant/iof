import { expect, it } from "vitest";

import { details } from "./details.ts";

it("lists every field the project gives its flags, with no value for one not set", () => {
  expect(details(["ticket", "state", "note"], { state: "approved", ticket: "FW-1" })).toEqual([
    { name: "ticket", value: "FW-1" },
    { name: "state", value: "approved" },
    { name: "note", value: undefined },
  ]);
});

it("keeps a value whose field the list read here lacks", () => {
  expect(details(["ticket"], { area: "display" })).toEqual([
    { name: "ticket", value: undefined },
    { name: "area", value: "display" },
  ]);
  // Before the project's fields are read, or for whoever may not read them, the values alone.
  expect(details(undefined, { area: "display" })).toEqual([{ name: "area", value: "display" }]);
});

it("takes an empty value as none", () => {
  expect(details(["ticket"], { ticket: "" })).toEqual([{ name: "ticket", value: undefined }]);
});
