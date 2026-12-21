import { describe, expect, it } from "vitest";

import { counted, heldIn, inWords, reached, sections, takesAway, unchanged, type Imported } from "./changes.ts";

/** What the server counts of a flag. */
const effect = (given: object = {}) => ({
  turns_on: 0,
  turns_off: 0,
  reverted: 0,
  on_trial: 0,
  not_yet_reported: 0,
  declaring: 5,
  versions: [{ firmware_version: "1.4.0", devices: 5 }],
  kept_off_now: [],
  kept_off_after: [],
  ...given,
});

/** The sections of a preview, each as its count and title over its rows in words. `counts` is
 * what is counted of each flag, once it is. */
function said(changes: object[], warnings: object[] = [], file: object = {}, counts?: Record<string, object>) {
  const preview = { changes: changes.map((change, at) => ({ line: at + 2, ...change })), warnings } as unknown as Imported;
  const reach = counts && new Map(Object.entries(counts).map(([flag, given]) => [flag, effect(given)]));
  const before = sections(preview, heldIn(JSON.stringify({ version: 1, ...file })));
  const shown = reach ? counted(before, reach) : before;
  // The counts only add to what is being read.
  before.forEach(({ rows, ...heading }, at) => {
    expect(shown[at]).toMatchObject(heading);
    rows.forEach(({ name, says }, row) => {
      expect(shown[at]!.rows[row]!.name).toBe(name);
      expect(shown[at]!.rows[row]!.says.slice(0, says.length)).toEqual(says);
    });
  });
  return Object.fromEntries(
    shown.map(({ number, title, rows }) => [
      `${number} ${title}`,
      rows.map(({ name, devices, says }) => [name, ...(devices ? [devices] : []), ...says.map(inWords)]),
    ]),
  );
}

const NONE = { disabled: new Set<string>(), frozen: new Set<string>() };

const set = (flag: string, scope: string, from: string, value: string, target = {}) => ({ action: "set_setting", flag, scope, from, value, ...target });

describe("a setting", () => {
  it.each([
    ["10%", "25%", "1 flag is set for more devices", "25% of all devices, was 10%"],
    ["unset", "on", "1 flag is set for more devices", "On for all devices"],
    ["off", "100%", "1 flag is set for more devices", "On for all devices"],
    ["25%", "on", "1 flag is set for more devices", "On for all devices, was 25%"],
    ["50%", "0%", "1 flag is set for fewer devices", "Off for all devices, was 50%"],
    ["on", "off", "1 flag is set for fewer devices", "Off for all devices"],
    // Nothing turned it on, so nothing is turned off.
    ["unset", "off", "1 flag changes in other ways", "Off for all devices"],
    ["on", "100%", "1 flag changes in other ways", "On for all devices"],
  ])("for all devices from %s to %s", (from, to, title, words) => {
    expect(said([set("a", "all", from, to)])).toEqual({ [title]: [["a", words]] });
  });

  it("of a group that had none takes the place of a rule the preview does not show", () => {
    expect(said([set("a", "group", "unset", "50%", { group: "lab" })])).toEqual({
      "1 flag is set for different devices": [["a", "50% of group lab, in place of the setting for all devices"]],
    });
    expect(said([set("a", "group", "unset", "off", { group: "lab" })])).toEqual({
      "1 flag is set for fewer devices": [["a", "Off for group lab"]],
    });
  });

  it("given to many devices is one line", () => {
    const many = Array.from({ length: 5000 }, (_, at) => set("a", "device", "unset", "on", { device: `d-${at}` }));
    expect(said([...many, set("a", "device", "on", "off", { device: "z" })])).toEqual({
      "1 flag is set for fewer devices": [["a", "Off for device z"]],
      "1 flag is set for more devices": [["a", "On for 5,000 devices: d-0, d-1, d-2 and 4,997 more"]],
    });
  });
});

describe("a flag that is off whatever is set", () => {
  const on = set("a", "all", "unset", "on");

  it("turns nothing on: disabled by the file", () => {
    expect(said([on, { action: "disable_flag", flag: "a" }], [], { flags: [{ name: "a", disabled: true }] })).toEqual({
      "1 flag is set for fewer devices": [["a", "Disabled, so off on every device whatever its settings say"]],
      "1 flag changes in other ways": [["a", "Unused while disabled: on for all devices"]],
    });
  });

  it("turns nothing on: disabled before, as the file says", () => {
    expect(said([on], [], { flags: [{ name: "a", disabled: true }] })).toEqual({
      "1 flag changes in other ways": [["a", "Unused while disabled: on for all devices"]],
    });
  });

  it("turns nothing on: disabled before, as the server warns", () => {
    const warning = { line: 4, flag: "a", message: 'the flag "a" is disabled and stays disabled: an import enables no flag' };
    expect(said([on], [warning])).toEqual({
      "1 flag stays disabled": [["a"]],
      "1 flag changes in other ways": [["a", "Unused while disabled: on for all devices"]],
    });
  });

  it("turns nothing on: frozen by the file", () => {
    expect(said([on, { action: "freeze_flag", flag: "a" }], [], { flags: [{ name: "a", frozen: true }] })).toEqual({
      "1 flag is set for different devices": [["a", "Frozen: the devices that have it keep it, and no other gets it"]],
      "1 flag changes in other ways": [["a", "Unused while frozen: on for all devices"]],
    });
  });

  it("turns nothing on: frozen before, as the server warns", () => {
    const warning = { line: 4, flag: "a", message: 'the flag "a" is frozen and stays frozen: an import unfreezes no flag' };
    expect(said([on], [warning])).toEqual({
      "1 flag stays frozen": [["a"]],
      "1 flag changes in other ways": [["a", "Unused while frozen: on for all devices"]],
    });
  });

  it("turns nothing on: closed by the file", () => {
    const state = { action: "set_state", flag: "a", state: "dropped", from: "active" };
    expect(said([on, state])).toEqual({
      "1 flag is set for fewer devices": [["a", "Closed as dropped"]],
      "1 flag changes in other ways": [["a", "Unused once closed: on for all devices"]],
    });
  });
});

describe("a flag closed or reopened", () => {
  const move = (from: string, state: string) => ({ action: "set_state", flag: "a", state, from });
  const revert = "Firmware without the flag runs the behaviour with no automatic revert";

  it("is put where its move goes until its devices are counted", () => {
    const warning = { line: 4, flag: "a", message: "closing it can turn it on" };
    expect(said([move("active", "kept")], [warning])).toEqual({ "1 flag is set for more devices": [["a", "Closed as kept", revert]] });
    expect(said([move("active", "dropped")], [warning])).toEqual({ "1 flag is set for fewer devices": [["a", "Closed as dropped"]] });
    expect(said([move("kept", "active")], [warning])).toEqual({ "1 flag is set for different devices": [["a", "Reopened"]] });
  });

  it("says how many devices it turns on and off", () => {
    expect(said([move("active", "kept")], [], {}, { a: { turns_on: 2, reverted: 1 } })).toEqual({
      "1 flag is set for more devices": [["a", "Turns on for 2 devices", "Closed as kept", revert, "1 device reverted it", "5 devices declare it"]],
    });
    expect(said([move("active", "dropped")], [], {}, { a: { turns_off: 1 } })).toEqual({
      "1 flag is set for fewer devices": [["a", "Turns off on 1 device", "Closed as dropped", "5 devices declare it"]],
    });
    expect(said([move("kept", "active")], [], {}, { a: { turns_on: 1, turns_off: 3 } })).toEqual({
      "1 flag is set for different devices": [["a", "Turns on for 1 device and off on 3 devices", "Reopened", "5 devices declare it"]],
    });
  });

  it("stays where it is when it turns none on or off", () => {
    expect(said([move("active", "kept")], [], {}, { a: {} })).toEqual({
      "1 flag is set for more devices": [["a", "Turns on or off for no device", "Closed as kept", revert, "5 devices declare it"]],
    });
    expect(said([move("dropped", "active")], [], {}, { a: { declaring: 0, versions: [] } })).toEqual({
      "1 flag is set for different devices": [["a", "Turns on or off for no device: none declares it", "Reopened"]],
    });
  });

  it("names the firmware that declares it", () => {
    const changes = [{ line: 4, ...move("active", "dropped") }];
    const shown = sections({ changes, warnings: [] } as unknown as Imported, NONE);
    const [off] = counted(shown, new Map([["a", effect({ turns_off: 1 })]]));
    expect(off!.rows[0]!.versions).toEqual([{ firmware_version: "1.4.0", devices: 5 }]);
  });
});

describe("a flag whose devices are counted", () => {
  it("says so in the same words, whatever changes it", () => {
    const changes = [
      set("a", "all", "10%", "25%"),
      set("b", "all", "on", "off"),
      set("c", "group", "unset", "50%", { group: "lab" }),
      { action: "disable_flag", flag: "d" },
    ];
    const counts = { a: { turns_on: 1200 }, b: { turns_off: 1 }, c: { turns_on: 2, turns_off: 3 }, d: {} };
    expect(said(changes, [], { flags: [{ name: "d", disabled: true }] }, counts)).toEqual({
      "2 flags are set for fewer devices": [
        ["d", "Turns on or off for no device", "Disabled, so off on every device whatever its settings say"],
        ["b", "Turns off on 1 device", "Off for all devices"],
      ],
      "1 flag is set for more devices": [["a", "Turns on for 1,200 devices", "25% of all devices, was 10%"]],
      "1 flag is set for different devices": [
        ["c", "Turns on for 2 devices and off on 3 devices", "50% of group lab, in place of the setting for all devices"],
      ],
    });
  });

  it("says each of its numbers where it is set for fewer and for more", () => {
    const changes = [set("a", "all", "10%", "25%"), set("a", "group", "on", "off", { group: "lab" })];
    expect(said(changes, [], {}, { a: { turns_on: 4 } })).toEqual({
      "1 flag is set for fewer devices": [["a", "Turns off on no device", "Off for group lab"]],
      "1 flag is set for more devices": [["a", "Turns on for 4 devices", "25% of all devices, was 10%"]],
    });
  });

  it("comes after all the rest where the file names only its group", () => {
    const changes = [
      { action: "set_group_devices", group: "lab", added: ["d"], removed: [] },
      { action: "create_field", on: "flag", name: "ticket" },
    ];
    const shown = said(changes, [], {}, { a: { turns_on: 1 }, b: {} });
    expect(Object.entries(shown).at(-1)).toEqual(["1 flag changes through its groups", [["a", "Turns on for 1 device"]]]);
  });

  it("is a new flag no device declares yet", () => {
    const changes = [{ action: "create_flag", flag: "a", description: "" }, set("a", "all", "unset", "on")];
    expect(said(changes, [], {}, { a: { declaring: 0, versions: [] } })).toEqual({
      "1 flag is set for more devices": [["a", "Turns on or off for no device: none declares it", "On for all devices"]],
      "1 new flag": [["a"]],
    });
  });

  it("is summed up", () => {
    const named = sections(
      { changes: [0, 1, 2].map((at) => ({ line: at, ...set(`f-${at}`, "all", "off", "on") })), warnings: [] } as unknown as Imported,
      NONE,
    );
    const sum = (...given: object[]) => reached(named, new Map(given.map((each, at) => [`f-${at}`, effect(each)])));
    expect(sum({ turns_on: 1 }, {}, { turns_off: 2 })).toBe("1 flag turns off on devices and 1 turns on.");
    expect(sum({ turns_on: 1 }, { turns_on: 1 })).toBe("2 flags turn on for devices.");
    expect(sum({}, {}, {}, { turns_off: 2 })).toBe("1 flag turns off on devices, 1 only through its groups.");
    expect(sum({})).toBe("No flag turns on or off for any device.");
  });
});

it("says a warning it does not know in the server's words", () => {
  expect(said([], [{ line: 1, flag: "a", message: "something new" }])).toEqual({ "1 flag changes in other ways": [["a", "Something new"]] });
});

it("says a new flag is off until something turns it on", () => {
  const create = (flag: string, description = "") => ({ action: "create_flag", flag, name: flag, description });
  const none = { firmware: [], hardware: [] };
  expect(
    said([
      create("a", "The new display"),
      create("b"),
      set("b", "all", "unset", "25%"),
      { action: "set_limits", flag: "b", from: none, firmware: [{ min: "1.4.0" }], hardware: ["B"] },
    ]),
  ).toEqual({
    "1 flag is set for more devices": [["b", "25% of all devices"]],
    "2 new flags": [
      ["a", "The new display", "Off on every device"],
      ["b", "Limited to firmware 1.4.0 and later on hardware B"],
    ],
  });
});

it("says which way limits move a flag", () => {
  const none = { firmware: [], hardware: [] };
  const some = { firmware: [{ exact: "2.0.0" }], hardware: [] };
  expect(
    said([
      { action: "set_limits", flag: "a", from: none, ...some },
      { action: "set_limits", flag: "b", from: some, ...none },
    ]),
  ).toEqual({
    "1 flag is set for fewer devices": [["a", "Limited to firmware 2.0.0"]],
    "1 flag is set for more devices": [["b", "On any firmware and hardware, was firmware 2.0.0"]],
  });
});

it("says what a group gains, loses and was", () => {
  const changes = [
    { action: "create_group", group: "new" },
    { action: "set_group_devices", group: "new", added: ["a", "b"], removed: [] },
    {
      action: "set_group_match",
      group: "lab",
      match: { site: "oslo" },
      from: {
        conditions: [
          { field: "site", op: "equals", value: "x" },
          { field: "modem", op: "below", value: "2.0.0" },
        ],
        any: true,
      },
    },
    { action: "set_group_devices", group: "old", added: [], removed: ["c"] },
  ];
  expect(said(changes)).toEqual({
    "3 groups are new or hold other devices": [
      ["new", "New", "Adds 2 devices: a, b"],
      ["lab", "Every device whose site is oslo, was every device whose site is x or modem is below 2.0.0"],
      ["old", "Removes 1 device: c"],
    ],
  });
});

it("keeps the name of every device a group loses", () => {
  const removed = ["a", "b", "c", "d", "e"];
  const changes = [{ line: 1, action: "set_group_devices", group: "lab", added: [], removed }];
  const [says] = sections({ changes, warnings: [] } as unknown as Imported, NONE)[0]!.rows[0]!.says;
  expect(inWords(says!)).toBe("Removes 5 devices: a, b, c and 2 more");
  expect(says).toMatchObject({ names: removed });
});

it("counts a fleet's field values", () => {
  const sites = ["oslo", "oslo", "bergen", "a", "b", "c"];
  const changes = sites.map((site, at) => ({ action: "set_device_fields", device: `d-${at}`, fields: { site }, from: at === 0 ? { site: "x" } : {} }));
  expect(said(changes)).toEqual({
    "6 devices get field values": [["site", "oslo on 2 devices", "bergen on d-2", "a on d-3", "2 other values on 2 devices", "Replaces the value of 1 device"]],
  });
});

it("takes something away where a flag can turn off", () => {
  const shown = (change: object) => sections({ changes: [{ line: 1, ...change }], warnings: [] } as unknown as Imported, NONE);
  expect(takesAway(shown(set("a", "all", "on", "off")))).toBe(true);
  expect(takesAway(shown({ action: "set_group_devices", group: "g", added: [], removed: ["d"] }))).toBe(true);
  // It can take the device out of a group a flag is on for.
  expect(takesAway(shown({ action: "set_device_fields", device: "d", fields: { site: "oslo" } }))).toBe(true);
  // Unless its devices were counted, and none of them loses a flag.
  expect(takesAway(shown({ action: "set_device_fields", device: "d", fields: { site: "oslo" } }), new Map([["a", effect({ turns_on: 1 })]]))).toBe(false);
  expect(takesAway(shown(set("a", "all", "off", "on")))).toBe(false);
  expect(takesAway(shown({ action: "create_group", group: "g" }))).toBe(false);
  // A standing exclusion turns every flag off on the devices of its group.
  expect(takesAway(shown({ action: "add_standing_exclusion", group: "g", why: "Bench rigs" }))).toBe(true);
});

it("says each section in short", () => {
  const changes = [
    set("a", "all", "on", "off"),
    set("b", "all", "off", "on"),
    set("c", "all", "off", "on"),
    { action: "create_field", on: "flag", name: "ticket" },
  ];
  expect(sections({ changes, warnings: [] } as unknown as Imported, NONE).map(({ brief }) => brief)).toEqual([
    "1 set for fewer",
    "2 set for more",
    "1 new field",
  ]);
});

it("says what a file does to fields, groups and templates beside flags", () => {
  const changes = [
    { action: "create_field", line: 2, on: "device", name: "region", connector: true, makes_groups: true, max_groups: 5 },
    { action: "create_group", line: 3, group: "region=north", made_by: "region" },
    { action: "create_flag_template", line: 4, name: "radio", description: "Behind a ticket" },
    { action: "edit_flag_template", line: 5, name: "starter" },
    { action: "set_flag_template_requirement", line: 6, required: true },
  ];
  const shown = sections({ changes, warnings: [] } as unknown as Imported, NONE);
  const of = (kind: string) => shown.find((section) => section.kind === kind)!.rows.map(({ name, says }) => [name, ...says]);
  expect(of("fields")).toEqual([["region", "Of devices, set by the connector, makes a group of each value, at most 5"]]);
  const fields = [
    { action: "create_field", line: 2, on: "flag", name: "state", choices: ["open", "done"] },
    { action: "set_field_choices", line: 3, on: "device", name: "tier", choices: ["standard", "vip"] },
  ];
  const choosing = sections({ changes: fields, warnings: [] } as unknown as Imported, NONE).find((section) => section.kind === "fields")!;
  expect(choosing.rows.map(({ name, says }) => [name, ...says])).toEqual([
    ["state", "Of flags, takes open, done"],
    ["tier", "Takes standard, vip"],
  ]);
  expect(choosing.brief).toBe("2 fields");
  expect(of("groups")).toEqual([["region=north", "New, made by the field region"]]);
  expect(of("templates")).toEqual([
    ["radio", "New: Behind a ticket"],
    ["starter", "Replaced whole: flags made from it keep what they were given"],
    ["Every new flag", "Must come from a template"],
  ]);
});

it("says which groups a file makes standing exclusions, and why", () => {
  const changes = [
    { action: "add_standing_exclusion", line: 7, group: "lab-rigs", why: "Bench rigs run test firmware" },
    { action: "add_standing_exclusion", line: 8, group: "returns", why: "Sent back", from: { why: "Returned" } },
  ];
  const [shown] = sections({ changes, warnings: [] } as unknown as Imported, NONE);
  expect(shown!.kind).toBe("standing");
  expect(shown!.brief).toBe("2 standing exclusions");
  expect(shown!.title).toBe("groups are made standing exclusions or given a new note");
  expect(shown!.tone).toBe("warn");
  expect(shown!.note).toBe("Every flag of the project, those made later included, is off for each device a standing exclusion holds.");
  expect(shown!.rows.map(({ name, line, says }) => [name, line, ...says])).toEqual([
    ["lab-rigs", 7, "New: Bench rigs run test firmware"],
    ["returns", 8, "Its note becomes: Sent back, was: Returned"],
  ]);
  const one = sections({ changes: changes.slice(0, 1), warnings: [] } as unknown as Imported, NONE)[0]!;
  expect([one.brief, one.title]).toEqual(["1 standing exclusion", "group is made a standing exclusion"]);
});

it("says what is so already", () => {
  const counts = (unchanged: number) => ({ created: 0, changed: 0, unchanged });
  expect(unchanged({ flags: counts(1), groups: counts(4), devices: counts(0), fields: counts(2), templates: counts(1), standing_exclusions: counts(0) })).toBe(
    "1 flag, 4 groups, 2 fields and 1 template",
  );
  expect(unchanged({ flags: counts(0), groups: counts(0), devices: counts(0), fields: counts(0), templates: counts(0), standing_exclusions: counts(2) })).toBe(
    "2 standing exclusions",
  );
  expect(unchanged({ flags: counts(0), groups: counts(0), devices: counts(0), fields: counts(0), templates: counts(0), standing_exclusions: counts(0) })).toBe(
    "",
  );
});
