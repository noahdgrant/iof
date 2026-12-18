import { expect, it } from "vitest";

import type { Session } from "../api/client.ts";
import { choicesOf, offered, type PluginAction } from "./actions.ts";

const action = (plugin: string, name: string, given: Partial<PluginAction> = {}): PluginAction => ({
  plugin,
  name,
  description: "",
  needs: "reading",
  applies_to: "project",
  input: { type: "object" },
  result: {},
  changes: false,
  ...given,
});

const ACTIONS = [
  action("a", "look"),
  action("a", "change", { needs: "setting_a_flag", changes: true }),
  action("a", "tune", { needs: "setting_a_flag", applies_to: "flag" }),
  action("b", "list"),
  action("b", "start", { needs: "setting_a_flag", applies_to: "flag" }),
];

const session = (permissions: string[], groups: string[] | null = null) => ({ permissions, groups }) as Session;
const names = (found: [string, PluginAction[]][]) => found.map(([plugin, actions]) => [plugin, actions.map(({ name }) => name)]);

it("offers each placement's actions by plugin, in the server's order", () => {
  const operator = session(["devices.read", "flags.set", "flags.set-all"]);
  expect(names(offered(ACTIONS, "project", operator))).toEqual([
    ["a", ["look", "change"]],
    ["b", ["list"]],
  ]);
  expect(names(offered(ACTIONS, "flag", operator))).toEqual([
    ["a", ["tune"]],
    ["b", ["start"]],
  ]);
});

it("offers only what the person's role allows", () => {
  expect(names(offered(ACTIONS, "project", session(["devices.read"])))).toEqual([
    ["a", ["look"]],
    ["b", ["list"]],
  ]);
  expect(names(offered(ACTIONS, "flag", session(["devices.read"])))).toEqual([]);
  expect(names(offered(ACTIONS, "project", session(["flags.set"], ["lab"])))).toEqual([["a", ["change"]]]);
  // Setting a flag for all devices is no one's who is limited to groups.
  expect(names(offered(ACTIONS, "flag", session(["flags.set-all"], ["lab"])))).toEqual([]);
});

it("offers an action that manages groups only to one who manages groups limited to none", () => {
  const regroup = [action("a", "regroup", { needs: "managing_groups", changes: true })];
  expect(names(offered(regroup, "project", session(["groups.manage"])))).toEqual([["a", ["regroup"]]]);
  expect(names(offered(regroup, "project", session(["groups.manage"], ["beta"])))).toEqual([]);
  expect(names(offered(regroup, "project", session(["devices.read", "flags.set"])))).toEqual([]);
});

it("reads a string's choices from the list the reading action answers, each by its label", () => {
  const from = { action: "places", list: "places", value: "id", label: "name" };
  const answer = {
    places: [{ id: "beta", name: "Group beta" }, { id: "lab" }, { id: "", name: "Nameless" }, { id: 3, name: "Not text" }, "loose", { id: "gamma", name: "" }, { id: "beta", name: "Again" }],
  };
  expect(choicesOf(from, answer)).toEqual([
    { value: "beta", label: "Group beta" },
    { value: "lab", label: "lab" },
    { value: "gamma", label: "gamma" },
  ]);
  for (const nothing of [null, "text", [], {}, { places: "not a list" }]) expect(choicesOf(from, nothing)).toEqual([]);
});
