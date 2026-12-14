import { expect, it } from "vitest";

import { byHand, idsTyped, membersOf, type Team } from "./members.ts";

it("starts with the members added by hand, and not those the provider gives", () => {
  const member = { kind: "person" as const, by_hand: true, from_provider: false };
  const team = {
    members: [
      { ...member, id: 1, name: "Ada" },
      { ...member, id: 2, name: "Vic", by_hand: false, from_provider: true },
      { ...member, id: 3, name: "Nia", from_provider: true },
      { ...member, id: 1, name: "ci", kind: "key" as const },
    ],
  } as Team;
  expect(byHand(team, "person").map(({ name }) => name)).toEqual(["Ada", "Nia"]);
  expect(byHand(team, "key")).toEqual([{ id: "1", name: "ci", detail: "ID 1" }]);
});

it("reads the IDs typed in", () => {
  expect(idsTyped(" 3, 14\n2 ")).toEqual(["3", "14", "2"]);
  expect(idsTyped("")).toEqual([]);
  expect(idsTyped("3 ada")).toBeUndefined();
  expect(idsTyped("0")).toBeUndefined();
});

it("sends each member once", () => {
  expect(membersOf(["3", "3"], ["3"])).toEqual([
    { kind: "person", id: 3 },
    { kind: "key", id: 3 },
  ]);
});
