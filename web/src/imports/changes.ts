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
  /** The first line of the file that asks for it. */
  line: number;
  says: Say[];
  /** For a flag closed or reopened, the devices that declare it. */
  versions?: Effect["versions"];
}

export interface Section {
  kind: "on" | "off" | "shifts" | "stays" | "frozen" | "created" | "others" | "groups" | "values" | "fields";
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
  say(name: string, line: number, ...says: Say[]): Row {
    const row = this.#rows.get(name) ?? { name, line, says: [] };
    row.line = Math.min(row.line, line);
    row.says.push(...says);
    this.#rows.set(name, row);
    return row;
  }
  has = (name: string) => this.#rows.has(name);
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

/** The flags' changes. `held` is what `heldIn` says of the file. */
function flagSections(changes: Change[], warnings: Warning[], { disabled, frozen }: Held): Section[] {
  const rows = { on: new Rows(), off: new Rows(), shifts: new Rows(), stays: new Rows(), frozen: new Rows(), created: new Rows(), others: new Rows() };
  const created = new Set(changes.flatMap(({ action, flag }) => (action === "create_flag" ? [flag!] : [])));
  const closed = new Set(changes.flatMap(({ action, state, flag }) => (action === "set_state" && state !== "active" ? [flag!] : [])));
  // Besides what closing and reopening does, the server warns of flags that stay disabled or
  // frozen.
  const stays = new Set<string>();
  const staysFrozen = new Set<string>();
  const effects = new Map<string, Effect>();
  // The flags whose devices the person may not read, so the server says only that.
  const untold = new Set<string>();
  for (const warning of warnings) {
    if (warning.effect) effects.set(warning.flag, warning.effect);
    else if (warning.message.includes("stays disabled")) stays.add(warning.flag);
    else if (warning.message.includes("stays frozen")) staysFrozen.add(warning.flag);
    else {
      untold.add(warning.flag);
      rows.others.say(warning.flag, warning.line, capital(warning.message));
    }
  }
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
    /** Where what changes nothing for a device is said. */
    const quiet = isNew ? rows.created : rows.others;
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
        if (off && !off.includes("frozen")) quiet.say(flag, line, off + words + was);
        else (isNew ? quiet : rows[way]).say(flag, line, capital(words + was));
        break;
      }
      case "disable_flag":
        if (isNew) quiet.say(flag, line, "Disabled");
        else rows.off.say(flag, line, "Disabled, so off on every device whatever its settings say");
        break;
      case "freeze_flag":
        if (isNew) quiet.say(flag, line, "Frozen, so on no device until it is unfrozen");
        else rows.shifts.say(flag, line, "Frozen: the devices that have it keep it, and no other gets it");
        break;
      case "set_state": {
        const to = change.state!;
        const before = (change.from as unknown as string) ?? "active";
        const what = to !== "active" ? `Closed as ${to}` : before === "active" ? "Stays active" : "Reopened";
        const effect = effects.get(flag);
        const { turns_on = 0, turns_off = 0, reverted = 0, declaring = 0, versions } = effect ?? {};
        const told: Row[] = [];
        if (turns_off > 0) told.push(rows.off.say(flag, line, `${what}. Turns off on ${count(turns_off)} ${devicesWord(turns_off)}`));
        if (turns_on > 0) told.push(rows.on.say(flag, line, `${what}. Turns on for ${count(turns_on)} ${devicesWord(turns_on)}`));
        if (told.length === 0) {
          told.push(quiet.say(flag, line, isNew || what === "Stays active" || declaring > 0 || untold.has(flag) ? what : `${what}. No device declares it`));
        }
        const [first] = told as [Row];
        if (declaring > 0) first.versions = versions;
        if (to === "kept" && !untold.has(flag)) {
          if (reverted > 0) first.says.push(`${count(reverted)} ${devicesWord(reverted)} reverted it`);
          first.says.push("Firmware without the flag runs the behaviour with no automatic revert");
        }
        break;
      }
      case "set_description":
        rows.others.say(flag, line, `Description: ${change.description || "none"}`);
        break;
      case "set_flag_fields":
        quiet.say(flag, line, ...Object.entries(change.fields ?? {}).map(([name, value]) => `${name}: ${value}`));
        break;
      default:
        quiet.say(flag, line, action.replaceAll("_", " "));
    }
  }
  for (const { flag, line, scope, names, move } of alike.values()) {
    const isNew = created.has(flag);
    const off = unused(flag);
    const says = settingWords(scope, names, move, off);
    if (off) (isNew ? rows.created : rows.others).say(flag, line, says);
    else rows[isNew && move.way !== "on" ? "created" : move.way].say(flag, line, says);
  }
  for (const [kind, held] of [["stays", stays], ["frozen", staysFrozen]] as const) {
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
    section("off", "flag turns off on some or all devices", "flags turn off on some or all devices", ["turns off", "turn off"], { tone: "crit" }),
    section("on", "flag turns on for more devices", "flags turn on for more devices", ["turns on", "turn on"], { tone: "good" }),
    section("shifts", "flag changes which devices get it", "flags change which devices get them", ["reaches other devices", "reach other devices"], { tone: "warn" }),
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
      rows.say(group!, line, "New");
    } else if (action === "set_group_devices") {
      for (const [verb, names] of [["Adds", added], ["Removes", removed]] as const) {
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
    note: "A group whose conditions name these fields gains or loses devices, and the flags set for that group turn on or off on them.",
    rows,
  };
}

function fieldSection(changes: Change[]): Section {
  const rows = changes
    .filter(({ action }) => action === "create_field")
    .map(({ name, line, on, version, reported }): Row => ({
      name: name!,
      line,
      says: [`Of ${on === "flag" ? "flags" : "devices"}${version ? ", holds a version" : ""}${reported ? ", reported by devices" : ""}`],
    }));
  const title = word(rows.length, "new field", "new fields");
  return { kind: "fields", number: rows.length, title, brief: `${count(rows.length)} ${title}`, rows };
}

/** What the import changes, what matters most first. A section with nothing in it is left out. */
export function sections({ changes, warnings }: Pick<Imported, "changes" | "warnings">, held: Held): Section[] {
  return [...flagSections(changes, warnings, held), groupSection(changes), valueSection(changes), fieldSection(changes)].filter(
    ({ number }) => number > 0,
  );
}

/** Whether the import can turn a flag off somewhere. */
export const takesAway = (shown: Section[]) =>
  shown.some(({ kind, tone }) => kind === "off" || kind === "shifts" || kind === "values" || (kind === "groups" && tone === "warn"));

/** What the file names that is as it says already: "2 flags and 4 groups". */
export function unchanged({ flags, groups, devices, fields }: Imported["summary"]): string {
  const parts = [
    [flags.unchanged, "flag", "flags"] as const,
    [groups.unchanged, "group", "groups"] as const,
    [devices.unchanged, "device", "devices"] as const,
    [fields.unchanged, "field", "fields"] as const,
  ].flatMap(([number, one, many]) => (number > 0 ? [`${count(number)} ${word(number, one, many)}`] : []));
  return parts.length > 1 ? `${parts.slice(0, -1).join(", ")} and ${parts.at(-1)}` : (parts[0] ?? "");
}
