import { expect, it } from "vitest";

import type { Session } from "../api/client.ts";
import { offered, type PluginAction } from "./actions.ts";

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
