/** A change log entry in words (design/ui.md, "Pages"). Every action has its own here, so
 * the change log, a flag's history and the install's log say the same of it. */
import type { components } from "../api/schema";
import { count, devicesWord } from "../lib/count.ts";
import { conditionsOf, conditionWords, type Condition } from "../groups/conditions.ts";

export type Entry = components["schemas"]["LogEntry"];
export type Action = Entry["action"];

/** Something an entry names. A flag, a group and a device have a page of their own. */
export interface Thing {
  kind: "flag" | "group" | "device" | "other";
  name: string;
  /** Whether the change removed it, so that it has no page to go to. */
  gone?: boolean;
  /** Whether to say what it is before its name: "the flag new-ui". */
  noun?: boolean;
}

/** What an entry says, to follow the name of who made the change. */
export type Phrase = (string | Thing)[];

type Definition = components["schemas"]["Field"];

/** The parts of a detail the words use. Each action gives its own, and an entry an earlier
 * version wrote may lack some. */
interface Detail {
  flag?: string | null;
  name?: string;
  id?: number;
  kind?: string;
  scope?: "all" | "group" | "device";
  value?: string;
  group?: string | null;
  device?: string | null;
  /** A group's devices, or how many a change is about. */
  devices?: string[] | number;
  retried?: number;
  settings_cleared?: number;
  /** Whether the change also ended a freeze. */
  unfrozen?: boolean;
  state?: string;
  from?: string;
  firmware?: unknown[];
  hardware?: unknown[];
  fields?: Record<string, string>;
  match?: Record<string, string>;
  conditions?: Condition[];
  any?: boolean;
  /** A key's or a person's level: viewer, member or project_admin. */
  level?: string | null;
  system_admin?: boolean;
  provider_group?: string | null;
  members?: unknown[];
  on?: string;
  /** An edited field's definition as it was and as it is. */
  before?: Definition;
  after?: Definition;
  values_removed?: number;
  field?: string;
  /** The values a field may take; none for any. */
  choices?: string[];
  url?: string;
  plugin?: string;
  attachment?: string;
  action?: string;
  enabled?: boolean;
  require_plugin_signatures?: boolean;
  /** Whether a project requires a flag template for every new flag. */
  required?: boolean;
  on_no_answer?: "allow" | "deny";
  /** A renamed project's new name; `from` is its old one. */
  to?: string;
  flags?: string[];
  changes?: { flag?: string }[];
  hooks?: { url?: string; plugin?: string; reason?: string }[];
  /** A standing exclusion's note of why; `was` is the one it replaced. */
  why?: string;
  was?: string;
}

function say(text: TemplateStringsArray, ...said: (string | Thing | Phrase)[]): Phrase {
  return text.flatMap((words, at) => [words, ...(at < said.length ? [said[at]!].flat() : [])]).filter((part) => part !== "");
}

const flagOf = ({ flag, name }: Detail): Thing => ({ kind: "flag", name: flag ?? name ?? "" });
const group = (name: string): Thing => ({ kind: "group", name });
const device = (name: string): Thing => ({ kind: "device", name });
const other = (name: string): Thing => ({ kind: "other", name });

/** What has an ID, by its name. An entry from before the log kept names has the ID alone. */
const named = ({ name, id }: Detail): Thing => other(name ?? String(id ?? ""));

function target({ scope, group: to, device: on }: Detail): Phrase {
  if (scope === "device") return say`the device ${device(on ?? "")}`;
  return scope === "group" || (scope === undefined && to) ? say`the group ${group(to ?? "")}` : say`all devices`;
}

const listed = (parts: Phrase[]): Phrase => parts.flatMap((part, at) => (at === 0 ? part : [", ", ...part]));

const LEVELS: Record<string, string> = { viewer: "a viewer", member: "a member", project_admin: "a project admin" };

/** What a key or a person was given: `made ... <level>`, or no level. */
const access = (who: Phrase, { level }: Detail): Phrase =>
  level ? say`made ${who} ${LEVELS[level] ?? level}` : say`gave ${who} no level`;

function fields(of: Phrase, { fields = {} }: Detail): Phrase {
  const values = Object.entries(fields).map(([name, value]) => `${name} = ${value}`);
  return values.length ? say`set the fields of ${of} to ${values.join(", ")}` : say`cleared the fields of ${of}`;
}

const setBy = ({ reported, connector, plugin }: Definition) => (reported ? "the device" : connector ? "the connector" : plugin ? "a plugin" : "operators");

/** What an edit changed of a field, each in words. */
function fieldChanges(before: Definition, after: Definition): string[] {
  const { max_groups: max, choices } = after;
  const changes: [boolean, string][] = [
    [before.name !== after.name, `renamed it ${after.name}`],
    [!before.version !== !after.version, `changed its type from ${before.version ? "version to text" : "text to version"}`],
    [setBy(before) !== setBy(after), `changed who sets it from ${setBy(before)} to ${setBy(after)}`],
    [!before.must_be_known !== !after.must_be_known, after.must_be_known ? "made a value required" : "made a value optional"],
    [Boolean(before.makes_groups) && !after.makes_groups, "stopped it making groups"],
    [
      Boolean(after.makes_groups) && (!before.makes_groups || before.max_groups !== max),
      `set it to make a group of each value, ${max === undefined ? "with no limit" : `up to ${count(max)}`}`,
    ],
    [JSON.stringify(before.choices ?? []) !== JSON.stringify(choices ?? []), choices?.length ? `set its allowed values to ${choices.join(", ")}` : "let it take any value"],
  ];
  return changes.filter(([changed]) => changed).map(([, words]) => words);
}

/** The decision hooks of an entry: by the plugin's name, or by where the hook is. */
const hooksOf = ({ hooks = [] }: Detail): Phrase =>
  listed(hooks.map(({ plugin, url }) => (plugin ? say`the plugin ${other(plugin)}` : say`the decision hook at ${other(url ?? "")}`)));

const reasons = ({ hooks = [] }: Detail) => [...new Set(hooks.map(({ reason }) => reason).filter(Boolean))].join("; ");

const SCHEDULE: Record<string, string> = { create: "created", pause: "paused", resume: "resumed", stop: "stopped" };

/** What the plugin's actions that name no flag did to its schedule templates. */
const SCHEDULE_TEMPLATE: Record<string, string> = {
  "schedule-template-create": "created",
  "schedule-template-edit": "edited",
  "schedule-template-delete": "deleted",
};

/** The states a flag had before one was closed as kept or dropped, in the entries of then. */
const BEFORE: Record<string, string> = { made_default: "made default", deprecated: "deprecated", retired: "retired" };

/** Where an action belongs in the filter's list. The install's are in its own log alone. */
export type Section = "Flags" | "Devices and groups" | "Access" | "Webhooks, hooks and plugins" | "Install";

interface Words {
  section: Section;
  /** The action in the filter's list. */
  label: string;
  says: (detail: Detail) => Phrase;
}

const flags = (label: string, says: Words["says"]): Words => ({ section: "Flags", label, says });
const fleet = (label: string, says: Words["says"]): Words => ({ section: "Devices and groups", label, says });
const people = (label: string, says: Words["says"]): Words => ({ section: "Access", label, says });
const links = (label: string, says: Words["says"]): Words => ({ section: "Webhooks, hooks and plugins", label, says });
/** The install's log has no filter, so its actions need no label. */
const install = (says: Words["says"]): Words => ({ section: "Install", label: "", says });

export const ACTIONS: Record<Action, Words> = {
  create_flag: flags("Flag created", (given) => say`created ${{ ...flagOf(given), noun: true }}`),
  delete_flag: flags("Flag deleted", (given) => say`deleted ${{ ...flagOf(given), gone: true, noun: true }}`),
  create_flag_template: flags("Flag template created", (given) => say`created the flag template ${named(given)}`),
  edit_flag_template: flags("Flag template edited", (given) => say`edited the flag template ${named(given)}`),
  delete_flag_template: flags("Flag template deleted", (given) => say`deleted the flag template ${named(given)}`),
  set_flag_template_requirement: flags("Flag template requirement changed", (given) =>
    given.required ? say`required a flag template for every new flag` : say`stopped requiring a flag template for every new flag`,
  ),
  set_setting: flags("Setting changed", (given) => {
    const { value = "" } = given;
    if (value === "unset") return say`cleared the setting of ${flagOf(given)} for ${target(given)}`;
    if (value === "on" || value === "off") return say`turned ${flagOf(given)} ${value} for ${target(given)}`;
    return say`set ${flagOf(given)} to ${value} of ${target(given)}`;
  }),
  set_limits: flags("Limits changed", (given) =>
    given.firmware?.length || given.hardware?.length
      ? say`changed the limits of ${flagOf(given)}`
      : say`removed the limits of ${flagOf(given)}`,
  ),
  disable_flag: flags("Flag disabled", (given) => say`disabled ${flagOf(given)}`),
  enable_flag: flags("Flag enabled", (given) =>
    given.settings_cleared || given.unfrozen
      ? say`enabled ${flagOf(given)}, which ${[given.settings_cleared && "cleared its settings", given.unfrozen && "ended its freeze"].filter(Boolean).join(" and ")}`
      : say`enabled ${flagOf(given)}`,
  ),
  freeze_flag: flags("Flag frozen", (given) => {
    const devices = typeof given.devices === "number" ? given.devices : 0;
    return say`froze ${flagOf(given)} on the ${count(devices)} ${devicesWord(devices)} that ${devices === 1 ? "has" : "have"} it`;
  }),
  unfreeze_flag: flags("Flag unfrozen", (given) => say`unfroze ${flagOf(given)}`),
  retry: flags("Flag retried", (given) => {
    const { device: on, retried = 0 } = given;
    if (retried === 0) {
      return on
        ? say`asked to retry ${flagOf(given)} on ${device(on)}, which needed no retry`
        : say`asked to retry ${flagOf(given)}, and no device needed it`;
    }
    return say`retried ${flagOf(given)} on ${on ? device(on) : `${count(retried)} ${devicesWord(retried)}`}`;
  }),
  set_state: flags("Flag closed or reopened", (given) => {
    const { state = "", from = "active" } = given;
    const before = BEFORE[state];
    if (before) return say`marked ${flagOf(given)} ${before}`;
    if (state !== "active") return say`closed ${flagOf(given)} as ${state}${given.unfrozen ? ", which ended its freeze" : ""}`;
    if (from === "active") return say`left ${flagOf(given)} active`;
    return BEFORE[from] ? say`marked ${flagOf(given)} active` : say`reopened ${flagOf(given)}`;
  }),
  add_owner: flags("Owner added", (given) => say`made the ${given.kind ?? ""} ${named(given)} an owner of ${flagOf({ flag: given.flag })}`),
  remove_owner: flags(
    "Owner removed",
    (given) => say`removed the ${given.kind ?? ""} ${named(given)} from the owners of ${flagOf({ flag: given.flag })}`,
  ),
  set_flag_fields: flags("Flag's fields set", (given) => fields([flagOf(given)], given)),
  set_flag_attachment: flags("Flag's attachment set", (given) => say`set the attachment ${other(given.attachment ?? "")} of the plugin ${other(given.plugin ?? "")} of ${flagOf(given)}`),
  remove_flag_attachment: flags("Flag's attachment removed", (given) => say`detached the attachment ${other(given.attachment ?? "")} of the plugin ${other(given.plugin ?? "")} from ${flagOf(given)}`),
  import: flags("File imported", ({ flags: [name] = [], changes }) => {
    if (changes === undefined) return say`imported a file`;
    // The log of one flag holds only what the file changed of that flag.
    if (name !== undefined && changes.every(({ flag }) => flag === name)) return say`imported a file that changed ${flagOf({ flag: name })}`;
    return say`imported a file that made ${count(changes.length)} ${changes.length === 1 ? "change" : "changes"}`;
  }),
  narrow_limits: flags("Limits narrowed", ({ flags: names = [] }) => {
    // The log of one flag holds only that flag of those narrowed.
    const [name] = names;
    if (names.length === 1 && name !== undefined) return say`narrowed the limits of ${flagOf({ flag: name })}`;
    return say`narrowed the limits of ${count(names.length)} ${names.length === 1 ? "flag" : "flags"}`;
  }),
  set_settings: flags("Setting changed on many flags", (given) => {
    // The log of one flag holds only that flag of those set.
    const { flags: names = [], value = "" } = given;
    const [name] = names;
    const of = names.length === 1 && name !== undefined ? flagOf({ flag: name }) : say`${count(names.length)} flags`;
    if (value === "unset") return say`cleared the setting of ${of} for ${target(given)}`;
    if (value === "on" || value === "off") return say`turned ${of} ${value} for ${target(given)}`;
    return say`set ${of} to ${value} of ${target(given)}`;
  }),
  deny_change: flags("Change denied", (given) => {
    const why = reasons(given);
    return say`was denied a change to ${flagOf(given)} by ${hooksOf(given)}${why ? `: ${why}` : ""}`;
  }),
  hook_unanswered: flags(
    "Change made without an answer",
    (given) => say`changed ${flagOf(given)} with no answer from ${hooksOf(given)}`,
  ),

  create_group: fleet("Group created", ({ name = "" }) => say`created the group ${group(name)}`),
  set_group_devices: fleet("Group's devices set", ({ group: name, devices }) => {
    const held = Array.isArray(devices) ? devices.length : 0;
    return say`set the group ${group(name ?? "")} to ${held ? `${count(held)} ${devicesWord(held)}` : "no devices"}`;
  }),
  add_group_devices: fleet("Devices added to a group", ({ group: name, devices }) => {
    const [one, ...more] = Array.isArray(devices) ? devices : [];
    if (one !== undefined && more.length === 0) return say`added the device ${device(one)} to the group ${group(name ?? "")}`;
    const added = more.length + 1;
    return say`added ${count(added)} ${devicesWord(added)} to the group ${group(name ?? "")}`;
  }),
  remove_group_devices: fleet("Devices removed from a group", ({ group: name, devices }) => {
    const [one, ...more] = Array.isArray(devices) ? devices : [];
    if (one !== undefined && more.length === 0) return say`removed the device ${device(one)} from the group ${group(name ?? "")}`;
    const removed = more.length + 1;
    return say`removed ${count(removed)} ${devicesWord(removed)} from the group ${group(name ?? "")}`;
  }),
  set_group_match: fleet("Group's conditions set", ({ group: name, any, match, conditions }) => {
    const all = conditionsOf({ match, conditions }).map(conditionWords);
    return all.length
      ? say`set the group ${group(name ?? "")} to the devices whose ${all.join(any ? " or " : " and ")}`
      : say`removed the conditions of the group ${group(name ?? "")}`;
  }),
  delete_group: fleet("Group deleted", ({ group: name }) => say`deleted the group ${{ ...group(name ?? ""), gone: true }}`),
  make_group: fleet("Group made from a field", ({ group: name, field = "", device: from }) =>
    from
      ? say`made the group ${group(name ?? "")} from the field ${other(field)} when the device ${device(from)} checked in`
      : say`made the group ${group(name ?? "")} from the field ${other(field)}`,
  ),
  add_standing_exclusion: fleet("Standing exclusion added", ({ group: name, why = "", was }) =>
    was === undefined
      ? say`made the group ${group(name ?? "")} a standing exclusion: ${why}`
      : say`changed why the group ${group(name ?? "")} is a standing exclusion to: ${why}`,
  ),
  remove_standing_exclusion: fleet(
    "Standing exclusion removed",
    ({ group: name, why = "" }) => say`removed the standing exclusion of the group ${group(name ?? "")}, which was: ${why}`,
  ),
  delete_device: fleet("Device deleted", (given) => say`deleted the device ${{ ...device(given.device ?? ""), gone: true }}`),
  request_full_report: fleet("Full report requested", (given) => say`requested a full report from the device ${device(given.device ?? "")}`),
  set_device_fields: fleet("Device's fields set", (given) => fields(say`the device ${device(given.device ?? "")}`, given)),
  create_field: fleet("Field created", ({ on = "", name = "", choices }) =>
    choices?.length
      ? say`created the ${on} field ${other(name)}, which takes ${choices.join(", ")}`
      : say`created the ${on} field ${other(name)}`,
  ),
  edit_field: fleet("Field edited", ({ on = "", name = "", before, after }) => {
    const changed = before && after ? fieldChanges(before, after) : [];
    return changed.length ? say`edited the ${on} field ${other(name)}: ${changed.join("; ")}` : say`edited the ${on} field ${other(name)}`;
  }),
  delete_field: fleet("Field removed", ({ on = "", name = "", values_removed: values = 0 }) =>
    values
      ? say`removed the ${on} field ${other(name)} and its value on ${count(values)} ${on}${values === 1 ? "" : "s"}`
      : say`removed the ${on} field ${other(name)}`,
  ),

  create_key: people("Key created", (given) => {
    if (given.kind === "connector") return say`created the connector key ${named(given)}`;
    if (given.system_admin) return say`created the system admin key ${named(given)}`;
    return given.level ? say`created the key ${named(given)} as ${LEVELS[given.level] ?? given.level}` : say`created the key ${named(given)}`;
  }),
  revoke_key: people("Key revoked", (given) => say`revoked the key ${named(given)}`),
  set_key_access: people("Key's access set", (given) => access(say`the key ${named(given)}`, given)),
  set_person_access: people("Person's access set", (given) => access([named(given)], given)),
  create_team: people("Team created", (given) => say`created the team ${named(given)}${linked(given)}`),
  edit_team: people("Team edited", (given) => say`edited the team ${named(given)}${linked(given)}`),
  delete_team: people("Team deleted", (given) => say`deleted the team ${named(given)}`),
  set_team_members: people("Team's members set", (given) => {
    const members = given.members?.length ?? 0;
    return say`set the team ${named(given)} to ${members === 0 ? "no members" : members === 1 ? "1 member" : `${count(members)} members`}`;
  }),

  create_webhook: links("Webhook created", ({ url = "" }) => say`created the webhook to ${other(url)}`),
  edit_webhook: links("Webhook edited", ({ url = "" }) => say`edited the webhook to ${other(url)}`),
  delete_webhook: links("Webhook deleted", ({ url = "" }) => say`deleted the webhook to ${other(url)}`),
  create_decision_hook: links("Decision hook created", ({ url = "" }) => say`created the decision hook at ${other(url)}`),
  edit_decision_hook: links("Decision hook edited", ({ url = "" }) => say`edited the decision hook at ${other(url)}`),
  delete_decision_hook: links("Decision hook deleted", ({ url = "" }) => say`deleted the decision hook at ${other(url)}`),
  // Logged for a new hook and for a change of its rule alone.
  add_plugin_hook: links(
    "Plugin set as a decision hook",
    ({ plugin = "", on_no_answer: rule }) =>
      say`set the plugin ${other(plugin)} as a decision hook${rule ? ` that ${rule === "deny" ? "denies" : "allows"} a change it does not answer` : ""}`,
  ),
  remove_plugin_hook: links(
    "Plugin no longer a decision hook",
    ({ plugin = "" }) => say`stopped the plugin ${other(plugin)} being a decision hook`,
  ),
  plugin_action: links("Schedule or plugin action", (given) => {
    const { plugin = "", action = "" } = given;
    const ours = plugin === "rollout-schedules";
    // An action with no flag is about every flag, as an edit of a schedule template is.
    if (!given.flag)
      return ours && SCHEDULE_TEMPLATE[action] ? say`${SCHEDULE_TEMPLATE[action]} a rollout schedule template` : say`used ${other(action)} of the plugin ${other(plugin)}`;
    const done = ours ? SCHEDULE[action] : undefined;
    return done
      ? say`${done} the rollout schedule of ${flagOf(given)} for ${target(given)}`
      : say`used ${other(action)} of the plugin ${other(plugin)} on ${flagOf(given)}`;
  }),

  create_project: install((given) => say`created the project ${named(given)}`),
  rename_project: install(({ from = "", to = "" }) => say`renamed the project ${other(from)} to ${other(to)}`),
  set_system_admin: install((given) =>
    given.system_admin ? say`made ${named(given)} a system admin` : say`stopped ${named(given)} being a system admin`,
  ),
  install_plugin: install((given) => say`installed the plugin ${named(given)}`),
  upgrade_plugin: install((given) => say`upgraded the plugin ${named(given)}`),
  delete_plugin: install((given) => say`deleted the plugin ${named(given)}`),
  set_plugin_enabled: install((given) => say`turned the plugin ${named(given)} ${given.enabled ? "on" : "off"}`),
  set_plugin_grant: install((given) => say`set what the plugin ${named(given)} may do`),
  set_plugin_limits: install((given) => say`set the limits of the plugin ${named(given)}`),
  set_plugin_settings: install((given) => say`set the settings of the plugin ${named(given)}`),
  set_plugin_maximum: install(() => say`set the most a plugin may be allowed`),
  set_require_plugin_signatures: install((given) =>
    given.require_plugin_signatures ? say`required plugins to be signed` : say`stopped requiring plugins to be signed`,
  ),
  add_publisher: install((given) => say`trusted the publisher ${named(given)}`),
  remove_publisher: install((given) => say`stopped trusting the publisher ${named(given)}`),
};

/** What kind of caller made a change, since a key and a person can have the same name. */
export const MADE: Record<Entry["by_kind"], string> = {
  key: "Made with a key",
  person: "Made by a person",
  plugin: "Made by a plugin",
  configuration: "Set by the server's configuration file",
};

function linked({ provider_group: to }: Detail): Phrase {
  return to ? say`, linked to the provider group ${other(to)}` : [];
}

/** What the entry did. An action from a newer server than these words is said by its name. */
export function said({ action, detail }: Pick<Entry, "action" | "detail">): Phrase {
  const words = ACTIONS[action] as Words | undefined;
  return words ? words.says(detail as Detail) : [String(action).replaceAll("_", " ")];
}

/** The project's actions by section, for the filter. */
export function sections(): { section: Section; actions: { action: Action; label: string }[] }[] {
  const all = Object.entries(ACTIONS) as [Action, Words][];
  return [...new Set(all.map(([, { section }]) => section))]
    .filter((section) => section !== "Install")
    .map((section) => ({
      section,
      actions: all.filter(([, words]) => words.section === section).map(([action, { label }]) => ({ action, label })),
    }));
}
