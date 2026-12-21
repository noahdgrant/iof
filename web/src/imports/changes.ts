/** What an import would change, grouped by what it means for the fleet: which flags turn on
 * for more devices, which turn off, and what else changes (design/ui.md, "Import and
 * export"). A file can hold a fleet, so each group counts what it holds and names only a few. */
import type { components } from "../api/schema";
import { limited, limitWords, type Limits } from "../flags/limits.ts";
import { conditionsOf, conditionWords, type Group } from "../groups/conditions.ts";
import { count, devicesWord } from "../lib/count.ts";

export type Imported = components["schemas"]["Imported"];
type Change = components["schemas"]["ImportChange"];
type Warning = components["schemas"]["ImportWarning"];
type Effect = components["schemas"]["FlagEffect"];

/** What the import does to each flag it can reach, once the server has counted it. */
export type Reach = ReadonlyMap<string, Effect>;

/** A line about many things: the words before their names, every name, and the words after. */
export interface Named {
  before: string;
  names: string[];
  after: string;
}

export type Say = string | Named;

/** One flag, group or field, and what happens to it. */
export interface Row {
  name: string;
  /** The first line of the file that asks for it. A flag can change through its groups alone. */
  line?: number;
  /** How many devices get or lose the flag, once they are counted. */
  devices?: string;
  says: Say[];
  /** What a flag that is closed or reopened becomes. */
  state?: Change["state"];
  /** For such a flag, once they are counted, the devices that declare it. */
  versions?: Effect["versions"];
}

export interface Section {
  kind: "on" | "off" | "shifts" | "stays" | "frozen" | "created" | "others" | "groups" | "values" | "fields" | "templates" | "standing" | "through";
  /** How many the section is about, which `title` follows. */
  number: number;
  title: string;
  /** The title in short, with its number. */
  brief: string;
  tone?: "good" | "warn" | "crit";
  note?: string;
  rows: Row[];
}

const word = (number: number, one: string, many: string) => (number === 1 ? one : many);

/** How many names or values are said at first, for all of them. */
export const MOST = 3;

/** A line as it is first shown. */
export function inWords(say: Say): string {
  if (typeof say === "string") return say;
  const more = say.names.length - MOST;
  return `${say.before}${say.names.slice(0, MOST).join(", ")}${more > 0 ? ` and ${count(more)} more` : ""}${say.after}`;
}

/** The share of devices a setting turns the flag on for, in percent. */
const share = (value: string) => (value === "on" ? 100 : value.endsWith("%") ? Number(value.slice(0, -1)) : 0);

const given = (value: string) => (share(value) >= 100 ? "on" : share(value) <= 0 ? "off" : value);

const capital = (words: string) => words.charAt(0).toUpperCase() + words.slice(1);

/** Rows by name, each with what is said of it, in the order they are first named. */
class Rows {
  readonly #rows = new Map<string, Row>();
  say(name: string, line: number | undefined, ...says: Say[]): Row {
    const row = this.#rows.get(name) ?? { name, line, says: [] };
    row.line = row.line === undefined || line === undefined ? (row.line ?? line) : Math.min(row.line, line);
    row.says.push(...says);
    this.#rows.set(name, row);
    return row;
  }
  has = (name: string) => this.#rows.has(name);
  get = (name: string) => this.#rows.get(name);
  list = () => [...this.#rows.values()];
}

/** The flags a file says are disabled, and those it says are frozen. */
export interface Held {
  disabled: Set<string>;
  frozen: Set<string>;
}

/** The file's flags that are disabled or frozen in it, and so are after the import, whether or
 * not that is a change. The preview accepted the file, so it has the format's shape. */
export function heldIn(text: string): Held {
  const { flags = [] } = JSON.parse(text) as components["schemas"]["ImportFile"];
  const named = (held: typeof flags) => new Set(held.map((flag) => flag.name));
  return { disabled: named(flags.filter((flag) => flag.disabled)), frozen: named(flags.filter((flag) => flag.frozen)) };
}

type Way = "on" | "off" | "shifts" | "others";

/** What a setting becomes for a target, and what it replaces where that says something. */
interface Move {
  way: Way;
  value: string;
  was?: string;
}

/** Which way a setting moves the flag. A group or device with no setting of its own had what
 * a rule below it gave, which the preview does not say. */
function moved(scope: Change["scope"], from: string, to: string, created: boolean): Move {
  const value = given(to);
  if (from === "unset" && scope !== "all") {
    return { way: value === "on" || value === "off" ? value : created ? "on" : "shifts", value };
  }
  const way = share(to) > share(from) ? "on" : share(to) < share(from) ? "off" : "others";
  // That one turned on was off, and one turned off on, goes without saying.
  const told = from === "unset" || given(from) === value || (share(from) % 100 === 0 && share(to) % 100 === 0);
  return { way, value, was: told ? undefined : given(from) };
}

/** A setting given to one target, or the same one to several. */
function settingWords(scope: Change["scope"], names: string[], { way, value, was }: Move, off: string | undefined): Say {
  const start = `${value} ${value === "on" || value === "off" ? "for" : "of"} `;
  const before = off ? off + start : capital(start);
  const after = (was === undefined ? "" : `, was ${was}`) + (way === "shifts" ? ", in place of the setting for all devices" : "");
  if (scope === "all") return `${before}all devices${after}`;
  if (names.length === 1) return `${before}${scope} ${names[0]}${after}`;
  return { before: `${before}${count(names.length)} ${scope}s: `, names, after };
}

const limitsWords = ({ firmware = [], hardware = [] }: Limits) =>
  [firmware.length > 0 && `firmware ${firmware.map(limitWords).join(", ")}`, hardware.length > 0 && `hardware ${hardware.join(", ")}`]
    .filter(Boolean)
    .join(" on ");

function groupWords(change: Change): string {
  const { match, conditions, any } = change;
  const held = conditionsOf({ match, conditions } as Group).map(conditionWords);
  return held.length === 0 ? "no conditions" : `every device whose ${held.join(any ? " or " : " and ")}`;
}

/** The flags' changes, each where what the file sets puts it. `held` is what `heldIn` says of
 * the file. */
function flagSections(changes: Change[], warnings: Warning[], { disabled, frozen }: Held): Section[] {
  const rows = { on: new Rows(), off: new Rows(), shifts: new Rows(), stays: new Rows(), frozen: new Rows(), created: new Rows(), others: new Rows() };
  const created = new Set(changes.flatMap(({ action, flag }) => (action === "create_flag" ? [flag!] : [])));
  const moves = new Set(changes.flatMap(({ action, flag }) => (action === "set_state" ? [flag!] : [])));
  const closed = new Set(changes.flatMap(({ action, state, flag }) => (action === "set_state" && state !== "active" ? [flag!] : [])));
  // Besides what closing and reopening does, the server warns of flags that stay disabled or
  // frozen.
  const stays = new Set<string>();
  const staysFrozen = new Set<string>();
  for (const { flag, line, message } of warnings) {
    if (message.includes("stays disabled")) stays.add(flag);
    else if (message.includes("stays frozen")) staysFrozen.add(flag);
    // That a closed or reopened flag can turn on or off is what its own row says.
    else if (!moves.has(flag)) rows.others.say(flag, line, capital(message));
  }
  const quiet = (flag: string) => (created.has(flag) ? rows.created : rows.others);
  /** Where a change that moves the flag `way` is said. */
  const placed = (flag: string, way: Way) => (way === "others" || (created.has(flag) && way !== "on") ? quiet(flag) : rows[way]);
  /** Why the flag's settings do nothing once the file is imported. */
  const unused = (flag: string) => {
    if (closed.has(flag)) return "Unused once closed: ";
    if (disabled.has(flag) || stays.has(flag)) return "Unused while disabled: ";
    return frozen.has(flag) || staysFrozen.has(flag) ? "Unused while frozen: " : undefined;
  };

  // The settings of a flag that do the same are one line, however many devices they name.
  const alike = new Map<string, { flag: string; line: number; scope: Change["scope"]; move: Move; names: string[] }>();
  for (const change of changes) {
    const { action, flag, line } = change;
    if (flag === undefined) continue;
    const isNew = created.has(flag);
    switch (action) {
      case "create_flag":
        rows.created.say(flag, line, ...(change.description ? [change.description] : []));
        break;
      case "set_setting": {
        const { scope, group, device, value = "" } = change;
        const move = moved(scope, (change.from as unknown as string) ?? "unset", value, isNew);
        const key = JSON.stringify([flag, scope, move]);
        const same = alike.get(key) ?? { flag, line, scope, move, names: [] };
        same.names.push(group ?? device ?? "");
        alike.set(key, same);
        break;
      }
      case "set_limits": {
        const before = change.from as unknown as Limits;
        const words = limited(change) ? `limited to ${limitsWords(change)}` : "on any firmware and hardware";
        const was = limited(before) ? `, was ${limitsWords(before)}` : "";
        const way = !limited(change) ? "on" : limited(before) ? "shifts" : "off";
        const off = unused(flag);
        // A limit still takes a frozen flag from a device that keeps it.
        if (off && !off.includes("frozen")) quiet(flag).say(flag, line, off + words + was);
        else (isNew ? quiet(flag) : placed(flag, way)).say(flag, line, capital(words + was));
        break;
      }
      case "disable_flag":
        if (isNew) quiet(flag).say(flag, line, "Disabled");
        else placed(flag, "off").say(flag, line, "Disabled, so off on every device whatever its settings say");
        break;
      case "freeze_flag":
        if (isNew) quiet(flag).say(flag, line, "Frozen, so on no device until it is unfrozen");
        else placed(flag, "shifts").say(flag, line, "Frozen: the devices that have it keep it, and no other gets it");
        break;
      case "set_state": {
        const to = change.state!;
        const before = (change.from as unknown as string) ?? "active";
        const what = to !== "active" ? `Closed as ${to}` : before === "active" ? "Stays active" : "Reopened";
        if (what === "Stays active") {
          quiet(flag).say(flag, line, what);
          break;
        }
        const row = placed(flag, to === "dropped" ? "off" : to === "kept" ? "on" : "shifts").say(flag, line, what);
        row.state = to;
        if (to === "kept") row.says.push("Firmware without the flag runs the behaviour with no automatic revert");
        break;
      }
      case "set_description":
        rows.others.say(flag, line, `Description: ${change.description || "none"}`);
        break;
      case "set_flag_fields":
        quiet(flag).say(flag, line, ...Object.entries(change.fields ?? {}).map(([name, value]) => `${name}: ${value}`));
        break;
      default:
        quiet(flag).say(flag, line, action.replaceAll("_", " "));
    }
  }
  for (const { flag, line, scope, names, move } of alike.values()) {
    const off = unused(flag);
    const says = settingWords(scope, names, move, off);
    (off ? quiet(flag) : placed(flag, move.way)).say(flag, line, says);
  }
  for (const [kind, held] of [
    ["stays", stays],
    ["frozen", staysFrozen],
  ] as const) {
    for (const flag of held) rows[kind].say(flag, warnings.find((warning) => warning.flag === flag)!.line);
  }
  for (const { name, says } of rows.created.list()) {
    if (!rows.on.has(name) && !unused(name)) says.push("Off on every device");
  }

  const section = (kind: keyof typeof rows, one: string, many: string, brief: [string, string], more: Partial<Section> = {}): Section => {
    const listed = rows[kind].list();
    const number = listed.length;
    return { kind, number, title: word(number, one, many), brief: `${count(number)} ${word(number, ...brief)}`, rows: listed, ...more };
  };
  return [
    section("off", "flag is set for fewer devices", "flags are set for fewer devices", ["set for fewer", "set for fewer"], { tone: "crit" }),
    section("on", "flag is set for more devices", "flags are set for more devices", ["set for more", "set for more"], { tone: "good" }),
    section("shifts", "flag is set for different devices", "flags are set for different devices", ["set differently", "set differently"], { tone: "warn" }),
    section("stays", "flag stays disabled", "flags stay disabled", ["stays disabled", "stay disabled"], {
      tone: "warn",
      note: "The file doesn't say so, and an import never enables a flag.",
    }),
    section("frozen", "flag stays frozen", "flags stay frozen", ["stays frozen", "stay frozen"], {
      tone: "warn",
      note: "The file doesn't say so, and an import never unfreezes a flag. What it sets takes effect once the flag is unfrozen.",
    }),
    section("created", "new flag", "new flags", ["new flag", "new flags"]),
    section("others", "flag changes in other ways", "flags change in other ways", ["other flag change", "other flag changes"]),
  ];
}

function groupSection(changes: Change[]): Section {
  const rows = new Rows();
  const created = new Set<string>();
  for (const change of changes) {
    const { action, group, line, added = [], removed = [] } = change;
    if (action === "create_group") {
      created.add(group!);
      rows.say(group!, line, change.made_by ? `New, made by the field ${change.made_by}` : "New");
    } else if (action === "set_group_devices") {
      for (const [verb, names] of [
        ["Adds", added],
        ["Removes", removed],
      ] as const) {
        if (names.length > 0) rows.say(group!, line, { before: `${verb} ${count(names.length)} ${devicesWord(names.length)}: `, names, after: "" });
      }
    } else if (action === "set_group_match") {
      const was = change.from ? `, was ${groupWords(change.from as unknown as Change)}` : "";
      rows.say(group!, line, capital(groupWords(change) + was));
    }
  }
  const listed = rows.list();
  const changed = listed.filter(({ name }) => !created.has(name)).length;
  return {
    kind: "groups",
    number: listed.length,
    title: word(listed.length, "group is new or holds other devices", "groups are new or hold other devices"),
    brief: `${count(listed.length)} ${word(listed.length, "group", "groups")}`,
    tone: changed > 0 ? "warn" : undefined,
    note: changed > 0 ? "A device that joins or leaves a group gets or loses the flags set for that group." : undefined,
    rows: listed,
  };
}

/** The groups the file makes standing exclusions, or gives a new note of why (IOF-400). Each
 * turns every flag off on the devices its group holds. */
function standingSection(changes: Change[]): Section {
  let renoted = 0;
  const rows = changes.flatMap(({ action, group, line, why = "", from }): Row[] => {
    if (action !== "add_standing_exclusion") return [];
    const was = typeof from === "object" ? (from as { why?: string }).why : undefined;
    if (was !== undefined) renoted += 1;
    return [{ name: group!, line, says: [was === undefined ? `New: ${why}` : `Its note becomes: ${why}, was: ${was}`] }];
  });
  // A new note alone turns no device off.
  const fresh = renoted === 0;
  return {
    kind: "standing",
    number: rows.length,
    title: fresh
      ? word(rows.length, "group is made a standing exclusion", "groups are made standing exclusions")
      : word(rows.length, "group is made a standing exclusion or given a new note", "groups are made standing exclusions or given a new note"),
    brief: `${count(rows.length)} ${word(rows.length, "standing exclusion", "standing exclusions")}`,
    tone: renoted < rows.length ? "warn" : undefined,
    note: "Every flag of the project, those made later included, is off for each device a standing exclusion holds.",
    rows,
  };
}

/** The devices' field values by field, with the values most devices get. */
function valueSection(changes: Change[]): Section {
  const given = changes.filter(({ action }) => action === "set_device_fields");
  const fields = new Map<string, { line: number; replaced: number; values: Map<string, { devices: number; first: string }> }>();
  for (const { line, device, fields: values = {}, from = {} } of given) {
    for (const [name, value] of Object.entries(values)) {
      const field = fields.get(name) ?? { line, replaced: 0, values: new Map() };
      const held = field.values.get(value) ?? { devices: 0, first: device! };
      held.devices += 1;
      field.values.set(value, held);
      if (Object.hasOwn(from as object, name)) field.replaced += 1;
      fields.set(name, field);
    }
  }
  const on = (devices: number) => `${count(devices)} ${devicesWord(devices)}`;
  const rows = [...fields].map(([name, { line, replaced, values }]): Row => {
    const most = [...values].sort(([, a], [, b]) => b.devices - a.devices);
    const says = most.slice(0, MOST).map(([value, { devices, first }]) => `${value} on ${devices === 1 ? first : on(devices)}`);
    const rest = most.slice(MOST);
    if (rest.length > 0) {
      const devices = rest.reduce((sum, [, held]) => sum + held.devices, 0);
      says.push(`${count(rest.length)} other ${word(rest.length, "value", "values")} on ${on(devices)}`);
    }
    if (replaced > 0) says.push(`Replaces the value of ${on(replaced)}`);
    return { name, line, says };
  });
  return {
    kind: "values",
    number: given.length,
    title: word(given.length, "device gets field values", "devices get field values"),
    brief: on(given.length),
    tone: "warn",
    note: "A group whose conditions name these fields can gain or lose devices, which then get or lose the flags set for that group.",
    rows,
  };
}

/** Whether a field makes groups of its values, and how many it may make. */
const makesGroups = ({ makes_groups, max_groups }: Change) =>
  makes_groups ? `makes a group of each value${max_groups === undefined ? "" : `, at most ${count(max_groups)}`}` : "";

function fieldSection(changes: Change[]): Section {
  const rows = changes
    .filter(({ action }) => action === "create_field" || action === "set_field_groups" || action === "set_field_choices")
    .map((change): Row => {
      const { action, name, line, on, version, reported, connector, plugin, must_be_known, choices } = change;
      const groups = makesGroups(change);
      const takes = choices?.length ? `takes ${choices.join(", ")}` : "";
      if (action === "set_field_groups") return { name: name!, line, says: [capital(groups)] };
      if (action === "set_field_choices") return { name: name!, line, says: [capital(takes)] };
      return {
        name: name!,
        line,
        says: [
          `Of ${on === "flag" ? "flags" : "devices"}${version ? ", holds a version" : ""}${reported ? ", reported by devices" : ""}${connector ? ", set by the connector" : ""}${plugin ? ", set by a plugin" : ""}${must_be_known ? ", must be known" : ""}${groups ? `, ${groups}` : ""}${takes ? `, ${takes}` : ""}`,
        ],
      };
    });
  const created = rows.length === changes.filter(({ action }) => action === "create_field").length;
  const title = created ? word(rows.length, "new field", "new fields") : word(rows.length, "field is new or changed", "fields are new or changed");
  return { kind: "fields", number: rows.length, title, brief: `${count(rows.length)} ${created ? title : word(rows.length, "field", "fields")}`, rows };
}

/** The flag templates the file makes or replaces, and whether it comes to require one. */
function templateSection(changes: Change[]): Section {
  const rows = changes.flatMap(({ action, name, line, description }): Row[] => {
    if (action === "create_flag_template") return [{ name: name!, line, says: [description ? `New: ${description}` : "New"] }];
    if (action === "edit_flag_template") return [{ name: name!, line, says: ["Replaced whole: flags made from it keep what they were given"] }];
    if (action === "set_flag_template_requirement") return [{ name: "Every new flag", line, says: ["Must come from a template"] }];
    return [];
  });
  const title = word(rows.length, "template change", "template changes");
  return { kind: "templates", number: rows.length, title, brief: `${count(rows.length)} ${title}`, rows };
}

/** What the import changes, what matters most first. A section with nothing in it is left out. */
export function sections({ changes, warnings }: Pick<Imported, "changes" | "warnings">, held: Held): Section[] {
  return [
    ...flagSections(changes, warnings, held),
    groupSection(changes),
    standingSection(changes),
    valueSection(changes),
    fieldSection(changes),
    templateSection(changes),
  ].filter(({ number }) => number > 0);
}

/** The sections of flags, in the order a flag's count looks for its row. */
const OF_FLAGS: Section["kind"][] = ["off", "on", "shifts", "created", "others", "stays", "frozen"];

const some = (devices: number) => (devices === 0 ? "no device" : `${count(devices)} ${devicesWord(devices)}`);

function turns({ turns_on, turns_off, declaring }: Effect): string {
  if (turns_on > 0 && turns_off > 0) return `Turns on for ${some(turns_on)} and off on ${some(turns_off)}`;
  if (turns_on > 0) return `Turns on for ${some(turns_on)}`;
  if (turns_off > 0) return `Turns off on ${some(turns_off)}`;
  return `Turns on or off for no device${declaring === 0 ? ": none declares it" : ""}`;
}

/** `shown` with what the server counted. Someone is reading it, so this only adds: every row
 * stays where it is, and the flags that only their groups reach follow all of them. */
export function counted(shown: Section[], reach: Reach): Section[] {
  const within = (kind: Section["kind"], flag: string) => shown.some((section) => section.kind === kind && section.rows.some(({ name }) => name === flag));
  const filled = shown.map((section) => {
    if (!OF_FLAGS.includes(section.kind)) return section;
    const rows = section.rows.map((row) => {
      const effect = reach.get(row.name);
      if (!effect) return row;
      const first = OF_FLAGS.find((kind) => within(kind, row.name));
      const both = within("off", row.name) && within("on", row.name);
      const { turns_on, turns_off, reverted, declaring, versions } = effect;
      const own = section.kind === "on" ? `Turns on for ${some(turns_on)}` : `Turns off on ${some(turns_off)}`;
      const devices = both && (section.kind === "on" || section.kind === "off") ? own : section.kind === first ? turns(effect) : undefined;
      if (!row.state) return { ...row, devices };
      const says = [...row.says];
      if (row.state === "kept" && reverted > 0) says.push(`${some(reverted)} reverted it`);
      if (declaring > 0) says.push(`${some(declaring)} ${word(declaring, "declares", "declare")} it`);
      return { ...row, devices, says, versions: declaring > 0 ? versions : undefined };
    });
    return { ...section, rows };
  });
  const through = throughGroups(shown, reach).map(([name, effect]): Row => ({ name, devices: turns(effect), says: [] }));
  if (through.length === 0) return filled;
  const title = word(through.length, "flag changes through its groups", "flags change through their groups");
  const section: Section = { kind: "through", number: through.length, title, brief: `${count(through.length)} through groups`, tone: "warn", rows: through };
  return [...filled, section];
}

/** The flags that turn on or off and are in no section: the file changes only their groups. */
const throughGroups = (shown: Section[], reach: Reach) => {
  const said = new Set(shown.filter(({ kind }) => OF_FLAGS.includes(kind)).flatMap(({ rows }) => rows.map(({ name }) => name)));
  return [...reach].filter(([flag, { turns_on, turns_off }]) => !said.has(flag) && turns_on + turns_off > 0);
};

/** Whether the import turns a flag off somewhere, or can while the devices are not counted. */
export const takesAway = (shown: Section[], reach?: Reach) =>
  reach
    ? [...reach.values()].some(({ turns_off }) => turns_off > 0)
    : shown.some(
        ({ kind, tone }) => kind === "off" || kind === "shifts" || kind === "values" || ((kind === "groups" || kind === "standing") && tone === "warn"),
      );

/** How many flags the import turns off and on anywhere, and how many of them it names only
 * the groups of. */
export function reached(shown: Section[], reach: Reach): string {
  const effects = [...reach.values()];
  const off = effects.filter(({ turns_off }) => turns_off > 0).length;
  const on = effects.filter(({ turns_on }) => turns_on > 0).length;
  if (off + on === 0) return "No flag turns on or off for any device.";
  const flags = (number: number, way: string) => `${count(number)} ${word(number, "flag turns", "flags turn")} ${way}`;
  const said =
    off === 0
      ? flags(on, "on for devices")
      : on === 0
        ? flags(off, "off on devices")
        : `${flags(off, "off on devices")} and ${count(on)} ${word(on, "turns", "turn")} on`;
  const through = throughGroups(shown, reach).length;
  return `${said}${through > 0 ? `, ${count(through)} only through ${word(through, "its", "their")} groups` : ""}.`;
}

/** What the file names that is as it says already: "2 flags and 4 groups". */
export function unchanged({ flags, groups, devices, fields, templates, standing_exclusions: standing }: Imported["summary"]): string {
  const parts = [
    [flags.unchanged, "flag", "flags"] as const,
    [groups.unchanged, "group", "groups"] as const,
    [devices.unchanged, "device", "devices"] as const,
    [fields.unchanged, "field", "fields"] as const,
    [templates?.unchanged ?? 0, "template", "templates"] as const,
    [standing?.unchanged ?? 0, "standing exclusion", "standing exclusions"] as const,
  ].flatMap(([number, one, many]) => (number > 0 ? [`${count(number)} ${word(number, one, many)}`] : []));
  return parts.length > 1 ? `${parts.slice(0, -1).join(", ")} and ${parts.at(-1)}` : (parts[0] ?? "");
}
