import { expect, it } from "vitest";

import { ACTIONS, said, sections, type Action, type Entry } from "./words.ts";

/** The words as the change log shows them. */
const words = (action: string, detail: Record<string, unknown> = {}) =>
  said({ action: action as Action, detail: detail as Entry["detail"] })
    .map((part) => (typeof part === "string" ? part : `${part.noun ? `the ${part.kind} ` : ""}${part.name}`))
    .join("");

it("says what was done to a flag, and for whom", () => {
  const flag = "new-ui";
  expect(words("create_flag", { name: flag })).toBe("created the flag new-ui");
  expect(words("set_setting", { flag, scope: "all", value: "on" })).toBe("turned new-ui on for all devices");
  expect(words("set_setting", { flag, scope: "group", group: "lab", value: "25%" })).toBe("set new-ui to 25% of the group lab");
  expect(words("set_setting", { flag, scope: "device", device: "s-1", value: "unset" })).toBe("cleared the setting of new-ui for the device s-1");
  expect(words("enable_flag", { flag, settings_cleared: 2 })).toBe("enabled new-ui, which cleared its settings");
  expect(words("enable_flag", { flag, settings_cleared: 1, unfrozen: true })).toBe("enabled new-ui, which cleared its settings and ended its freeze");
  expect(words("freeze_flag", { flag, devices: 1200 })).toBe("froze new-ui on the 1,200 devices that have it");
  expect(words("freeze_flag", { flag, devices: 1 })).toBe("froze new-ui on the 1 device that has it");
  expect(words("freeze_flag", { flag, devices: 0 })).toBe("froze new-ui on the 0 devices that have it");
  expect(words("unfreeze_flag", { flag })).toBe("unfroze new-ui");
  expect(words("set_state", { flag, state: "kept", from: "active", unfrozen: true })).toBe("closed new-ui as kept, which ended its freeze");
  expect(words("retry", { flag, device: null, retried: 1 })).toBe("retried new-ui on 1 device");
  expect(words("set_state", { flag, state: "kept", from: "active" })).toBe("closed new-ui as kept");
  expect(words("set_state", { flag, state: "dropped", from: "active" })).toBe("closed new-ui as dropped");
  expect(words("set_state", { flag, state: "active", from: "kept" })).toBe("reopened new-ui");
  expect(words("set_state", { flag, state: "active", from: "dropped" })).toBe("reopened new-ui");
  expect(words("set_flag_fields", { flag, fields: { area: "power" } })).toBe("set the fields of new-ui to area = power");
  expect(words("set_flag_fields", { flag, fields: {} })).toBe("cleared the fields of new-ui");
  expect(words("set_flag_attachment", { flag, plugin: "rollout-schedules", attachment: "rollout" })).toBe(
    "set the attachment rollout of the plugin rollout-schedules of new-ui",
  );
  expect(words("remove_flag_attachment", { flag, plugin: "rollout-schedules", attachment: "rollout" })).toBe(
    "detached the attachment rollout of the plugin rollout-schedules from new-ui",
  );
  expect(words("set_flag_template_requirement", { required: true })).toBe("required a flag template for every new flag");
  expect(words("set_flag_template_requirement", { required: false })).toBe("stopped requiring a flag template for every new flag");
});

it("says of an entry from before flags were closed what was done then", () => {
  expect(words("set_state", { flag: "a", state: "made_default", from: "active" })).toBe("marked a made default");
  expect(words("set_state", { flag: "a", state: "deprecated", from: "made_default" })).toBe("marked a deprecated");
  expect(words("set_state", { flag: "a", state: "retired", from: "deprecated" })).toBe("marked a retired");
  expect(words("set_state", { flag: "a", state: "active", from: "deprecated" })).toBe("marked a active");
});

it("names who denied a change and why", () => {
  const hooks = [{ id: 1, url: "https://gate.example", reason: "not on a Friday" }];
  expect(words("deny_change", { flag: "new-ui", hooks })).toBe("was denied a change to new-ui by the decision hook at https://gate.example: not on a Friday");
  expect(words("hook_unanswered", { flag: "new-ui", hooks: [{ plugin: "freeze" }] })).toBe("changed new-ui with no answer from the plugin freeze");
});

it("says what a group holds", () => {
  expect(words("set_group_devices", { group: "lab", devices: ["a", "b"] })).toBe("set the group lab to 2 devices");
  expect(words("add_group_devices", { group: "lab", devices: ["a", "b"] })).toBe("added 2 devices to the group lab");
  expect(words("add_group_devices", { group: "lab", devices: ["a"] })).toBe("added the device a to the group lab");
  expect(words("remove_group_devices", { group: "lab", devices: ["a", "b", "c"] })).toBe("removed 3 devices from the group lab");
  expect(words("remove_group_devices", { group: "lab", devices: ["c"] })).toBe("removed the device c from the group lab");
  expect(words("set_group_match", { group: "north", match: { site: "oslo" } })).toBe("set the group north to the devices whose site is oslo");
  const conditions = [
    { field: "site", op: "equals", value: "oslo" },
    { field: "modem", op: "at_least", value: "2.0.0" },
  ];
  expect(words("set_group_match", { group: "north", conditions, any: true })).toBe(
    "set the group north to the devices whose site is oslo or modem is at least 2.0.0",
  );
  expect(words("set_group_match", { group: "north", conditions: [] })).toBe("removed the conditions of the group north");
});

it("says which group was made a standing exclusion or taken off them, and why", () => {
  expect(words("add_standing_exclusion", { group: "lab-rigs", why: "Bench rigs run test firmware" })).toBe(
    "made the group lab-rigs a standing exclusion: Bench rigs run test firmware",
  );
  expect(words("add_standing_exclusion", { group: "lab-rigs", why: "Test firmware", was: "Bench rigs" })).toBe(
    "changed why the group lab-rigs is a standing exclusion to: Test firmware",
  );
  expect(words("remove_standing_exclusion", { group: "lab-rigs", why: "Bench rigs run test firmware" })).toBe(
    "removed the standing exclusion of the group lab-rigs, which was: Bench rigs run test firmware",
  );
});

it("says which field made a group", () => {
  expect(words("make_group", { group: "site=oslo", field: "site", value: "oslo", device: "d1" })).toBe(
    "made the group site=oslo from the field site when the device d1 checked in",
  );
  expect(words("delete_group", { group: "site=oslo" })).toBe("deleted the group site=oslo");
});

it("says who was given what access, by name", () => {
  expect(words("create_key", { id: 3, name: "ci", kind: "operator", level: "member" })).toBe("created the key ci as a member");
  expect(words("set_key_access", { id: 3, name: "ci", level: "project_admin" })).toBe("made the key ci a project admin");
  expect(words("set_person_access", { id: 1, name: "Ada", level: "viewer" })).toBe("made Ada a viewer");
  expect(words("set_person_access", { id: 1, name: "Ada", level: null })).toBe("gave Ada no level");
  expect(words("create_key", { id: 4, name: "root", kind: "operator", level: "project_admin", system_admin: true })).toBe("created the system admin key root");
  expect(words("add_owner", { flag: "new-ui", kind: "team", id: 2, name: "Modem" })).toBe("made the team Modem an owner of new-ui");
  // An entry from before the log kept names.
  expect(words("revoke_key", { id: 3 })).toBe("revoked the key 3");
});

it("says what was done to a schedule, and by name what another plugin did", () => {
  const schedule = { plugin: "rollout-schedules", flag: "new-ui" };
  expect(words("plugin_action", { ...schedule, action: "create", group: null })).toBe("created the rollout schedule of new-ui for all devices");
  expect(words("plugin_action", { ...schedule, action: "stop", group: "lab" })).toBe("stopped the rollout schedule of new-ui for the group lab");
  expect(words("plugin_action", { ...schedule, action: "edit", group: null })).toBe("edited the rollout schedule of new-ui for all devices");
  expect(words("plugin_action", { plugin: "canary", action: "probe", flag: "new-ui" })).toBe("used probe of the plugin canary on new-ui");
  // An action that names no flag.
  expect(words("plugin_action", { plugin: "rollout-schedules", action: "schedule-template-create", flag: null, group: null })).toBe(
    "created a rollout schedule template",
  );
  expect(words("plugin_action", { plugin: "rollout-schedules", action: "schedule-template-edit", flag: null, group: null })).toBe(
    "edited a rollout schedule template",
  );
  expect(words("plugin_action", { plugin: "canary", action: "tidy", flag: null, group: null })).toBe("used tidy of the plugin canary");
});

it("has words for every action, whatever its detail lacks, and for one it does not know", () => {
  for (const action of Object.keys(ACTIONS)) expect(words(action), action).not.toMatch(/undefined|null|\[object|_/);
  expect(words("paint_flag")).toBe("paint flag");
});

it("offers each of the project's actions once, and none of the install's", () => {
  const offered = sections().flatMap(({ actions }) => actions.map(({ action }) => action));
  expect(new Set(offered).size).toBe(offered.length);
  expect(offered).toContain("set_state");
  expect(offered).not.toContain("create_project");
});

it("says what a project was called and what it is called now", () => {
  expect(words("rename_project", { from: "demo", to: "heat-pumps" })).toBe("renamed the project demo to heat-pumps");
});

it("does not say a retry was made where none was", () => {
  expect(words("retry", { flag: "new-ui", device: "sensor-1", retried: 1 })).toBe("retried new-ui on sensor-1");
  expect(words("retry", { flag: "new-ui", device: "sensor-1", retried: 0 })).toBe("asked to retry new-ui on sensor-1, which needed no retry");
  expect(words("retry", { flag: "new-ui", device: null, retried: 12 })).toBe("retried new-ui on 12 devices");
  expect(words("retry", { flag: "new-ui", device: null, retried: 0 })).toBe("asked to retry new-ui, and no device needed it");
});

it("says what a plugin's decision hook does without an answer, whether it is new or only its rule is", () => {
  expect(words("add_plugin_hook", { plugin: "canary", on_no_answer: "deny" })).toBe(
    "set the plugin canary as a decision hook that denies a change it does not answer",
  );
  expect(words("add_plugin_hook", { plugin: "canary", on_no_answer: "allow" })).toBe(
    "set the plugin canary as a decision hook that allows a change it does not answer",
  );
});

it("names who became a system admin, and who stopped being one", () => {
  expect(words("set_system_admin", { id: 2, name: "Vic Viewer", system_admin: true })).toBe("made Vic Viewer a system admin");
  expect(words("set_system_admin", { id: 2, name: "Vic Viewer", system_admin: false })).toBe("stopped Vic Viewer being a system admin");
});

it("has no words for the roles there are no longer", () => {
  for (const action of ["create_role", "edit_role", "delete_role", "set_install_admin"]) expect(ACTIONS).not.toHaveProperty(action);
});

it("says what an import changed, or the one flag it is asked of", () => {
  const changes = [{ flag: "new-ui" }, { flag: "new-ui" }, { group: "lab" }];
  expect(words("import", { flags: ["new-ui"], changes })).toBe("imported a file that made 3 changes");
  expect(words("import", { flags: ["new-ui"], changes: changes.slice(0, 2) })).toBe("imported a file that changed new-ui");
  expect(words("import", { flags: [], changes: changes.slice(2) })).toBe("imported a file that made 1 change");
});

it("says how many flags a narrowing changed, or the one flag it is asked of", () => {
  expect(words("narrow_limits", { flags: ["new-ui", "radio"] })).toBe("narrowed the limits of 2 flags");
  expect(words("narrow_limits", { flags: ["new-ui"] })).toBe("narrowed the limits of new-ui");
});

it("says how many flags one setting was given, or the one flag it is asked of", () => {
  const off = { scope: "group", group: "vip", value: "off" };
  expect(words("set_settings", { ...off, flags: ["new-ui", "radio"] })).toBe("turned 2 flags off for the group vip");
  expect(words("set_settings", { ...off, flags: ["new-ui"] })).toBe("turned new-ui off for the group vip");
  expect(words("set_settings", { scope: "all", value: "25%", flags: ["a", "b", "c"] })).toBe("set 3 flags to 25% of all devices");
});

it("says which values a field takes, or that it takes any", () => {
  expect(words("create_field", { on: "device", name: "tier", choices: ["standard", "vip"] })).toBe("created the device field tier, which takes standard, vip");
  expect(words("create_field", { on: "flag", name: "state" })).toBe("created the flag field state");
});

it("says each part an edit changed of a field, from what to what", () => {
  const field = { on: "device", name: "tier" };
  const edit = (before: object, after: object) => words("edit_field", { ...field, before: { ...field, ...before }, after: { ...field, ...after } });
  expect(edit({}, { name: "plan" })).toBe("edited the device field tier: renamed it plan");
  expect(edit({}, { version: true })).toBe("edited the device field tier: changed its type from text to version");
  expect(edit({ choices: ["vip"] }, { connector: true, must_be_known: true })).toBe(
    "edited the device field tier: changed who sets it from operators to the connector; made a value required; let it take any value",
  );
  expect(edit({ must_be_known: true }, {})).toBe("edited the device field tier: made a value optional");
  const site = { connector: true, must_be_known: false };
  expect(edit(site, { ...site, makes_groups: true, max_groups: 20 })).toBe("edited the device field tier: set it to make a group of each value, up to 20");
  expect(edit({ ...site, makes_groups: true, max_groups: 20 }, { ...site, makes_groups: true })).toBe(
    "edited the device field tier: set it to make a group of each value, with no limit",
  );
  expect(edit({ ...site, makes_groups: true }, site)).toBe("edited the device field tier: stopped it making groups");
  expect(edit({}, { choices: ["open", "done"] })).toBe("edited the device field tier: set its allowed values to open, done");
});
