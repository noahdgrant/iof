import { expect, it } from "vitest";

import type { Session } from "../api/client.ts";
import type { PluginAction } from "./actions.ts";
import { WITH_PAGES_OF_ITS_OWN } from "./own-pages.ts";
import { placeOf, placesOf } from "./places.ts";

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

const guide = (plugin: string, title: string, summary = "") => ({ name: plugin, title, summary, plugin });

const ACTIONS = [
  action("tickets", "find"),
  action("tickets", "link", { needs: "setting_a_flag", changes: true }),
  action("only-flags", "tune", { needs: "setting_a_flag", applies_to: "flag" }),
  action("writer", "regroup", { needs: "managing_groups", changes: true }),
  action("rollout-schedules", "schedule-template-list"),
  action("no-guide", "look"),
];
const GUIDES = [guide("tickets", "Ticket sync", "Links flags to tickets."), { name: "zephyr", title: "Zephyr", summary: "", plugin: null }];
const reader = { role: "viewer", permissions: ["devices.read"], groups: null, own_flags: false } as unknown as Session;

it("gives a place to each plugin with project-wide actions the person may run, named by its guide's title or else its name", () => {
  expect(placesOf(ACTIONS, GUIDES, reader)).toEqual([
    { plugin: "tickets", title: "Ticket sync", summary: "Links flags to tickets.", guided: true },
    { plugin: "no-guide", title: "no-guide", summary: "", guided: false },
  ]);
});

it("gives no place to a plugin whose own pages offer its actions", () => {
  expect(WITH_PAGES_OF_ITS_OWN).toEqual({ "rollout-schedules": "/schedules" });
  expect(placesOf(ACTIONS, GUIDES, reader).map(({ plugin }) => plugin)).not.toContain("rollout-schedules");
});

it("says why a plugin has no place: off, its own pages, or nothing the person may run", () => {
  expect(placeOf(ACTIONS, GUIDES, reader, "tickets")).toMatchObject({ is: "here", actions: [{ name: "find" }] });
  expect(placeOf(ACTIONS, GUIDES, reader, "writer")).toEqual({ is: "nothing", title: "writer" });
  expect(placeOf(ACTIONS, GUIDES, reader, "only-flags")).toEqual({ is: "nothing", title: "only-flags" });
  // Named as the rail names its own pages, as it has no guide.
  expect(placeOf(ACTIONS, GUIDES, reader, "rollout-schedules")).toEqual({ is: "own-pages", title: "Rollout schedules" });
  expect(placeOf([], GUIDES, reader, "tickets")).toEqual({ is: "off", title: "Ticket sync" });
});
