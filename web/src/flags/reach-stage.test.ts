import { describe, expect, it } from "vitest";

import type { Schedule } from "../schedules/schedule.ts";
import type { Flag } from "./describe.ts";
import { reachOf, stageOf, type Offers } from "./reach-stage.ts";
import type { May } from "./rules.tsx";

const flag = (settings: Partial<Flag["settings"]>, rest: Partial<Flag> = {}) =>
  ({
    name: "new-ui",
    state: "active",
    disabled: null,
    frozen: null,
    ...rest,
    settings: { all_devices: null, groups: {}, devices: {}, ...settings },
  }) as Flag;

const ALL: May = {
  disable: true,
  freeze: true,
  limits: true,
  setAll: true,
  setGroup: () => true,
  addGroup: true,
  setDevice: true,
  retry: true,
};
const NONE: May = {
  ...ALL,
  disable: false,
  freeze: false,
  limits: false,
  setAll: false,
  setGroup: () => false,
  addGroup: false,
  setDevice: false,
  retry: false,
};

const everything: Offers = { may: ALL, closes: true, setsAll: true, done: false, schedules: { creates: true } };
const viewer: Offers = { may: NONE, closes: false, setsAll: false, done: false };

const schedule = (rest: Partial<Schedule> = {}): Schedule => ({
  flag: "new-ui",
  group: null,
  state: "running",
  step: 2,
  steps: [
    { percent: 10, wait_seconds: 3600 },
    { percent: 25, wait_seconds: 3600 },
    { percent: 100, wait_seconds: 0 },
  ],
  percent: 25,
  confirmed_percent: 95,
  revert_limit: null,
  since: 0,
  reason: "",
  waiting: "",
  created_by: "Ada Admin",
  schedule_template: "standard",
  ...rest,
});

/** A flag's counts with every device it is on for confirmed, but for what `rest` says. */
const counted = (rest: Partial<NonNullable<Offers["counts"]>> = {}): NonNullable<Offers["counts"]> => ({
  on_for: 2,
  reverted: { devices: 0, reset: 0, failure: 0, lost_contact: 0 },
  ...rest,
});

/** The words of the steps offered: the first is the primary one, if there is one. */
const steps = (offered: ReturnType<typeof reachOf>) => ({
  primary: offered.primary?.words,
  more: offered.more.map((step) => step.words),
});

describe("the stage", () => {
  it.each([
    ["no setting", {}, "none"],
    ["a setting of off", { all_devices: "off" }, "none"],
    ["a group at 0%", { groups: { lab: "0%" } }, "none"],
    ["a group", { groups: { lab: "on" } }, "groups"],
    ["a group at a percentage", { groups: { lab: "50%" } }, "groups"],
    ["a device", { devices: { "sensor-1": "on" } }, "groups"],
    ["a percentage", { all_devices: "25%" }, "percent"],
    ["a percentage and a group", { all_devices: "25%", groups: { lab: "on" } }, "percent"],
    ["all devices", { all_devices: "on" }, "every"],
    ["all devices at 100%", { all_devices: "100%" }, "every"],
  ] as const)("is where the settings reach: %s", (_, settings, stage) => {
    expect(stageOf(flag(settings))).toBe(stage);
  });

  it("stays where the settings reach while the flag is frozen or disabled", () => {
    const at = { by: "Ada Admin", at: 0 } as unknown as NonNullable<Flag["frozen"]>;
    expect(stageOf(flag({ all_devices: "10%" }, { frozen: at }))).toBe("percent");
    expect(stageOf(flag({ groups: { lab: "on" } }, { disabled: at }))).toBe("groups");
  });

  it.each(["kept", "dropped"] as const)("is closed once the flag is closed as %s", (state) => {
    expect(stageOf(flag({ all_devices: "on" }, { state }))).toBe("closed");
  });
});

describe("the title", () => {
  it.each([
    [{}, "On for no device yet"],
    [{ groups: { lab: "on", beta: "on" } }, "On for 2 groups"],
    [{ groups: { lab: "on" }, devices: { "sensor-1": "on" } }, "On for 1 group and 1 device"],
    [{ all_devices: "25%", groups: { lab: "on", beta: "on" } }, "On for 25% of devices, and 2 groups"],
    [{ all_devices: "on" }, "On for every device"],
  ] as const)("says where it reaches: %j", (settings, title) => {
    expect(reachOf(flag(settings), everything).title).toBe(title);
  });

  it("says a frozen flag is held where its settings reach, and a disabled one is off everywhere", () => {
    const at = { by: "Ada Admin", at: 0 } as unknown as NonNullable<Flag["frozen"]>;
    expect(reachOf(flag({ all_devices: "10%" }, { frozen: at }), everything).title).toBe("Frozen at 10% of devices");
    expect(reachOf(flag({ groups: { lab: "on" } }, { disabled: at }), everything).title).toBe("Disabled: off on every device");
  });

  it.each([
    ["kept", "Closed as kept"],
    ["dropped", "Closed as dropped"],
  ] as const)("says a flag closed as %s is closed", (state, title) => {
    expect(reachOf(flag({ all_devices: "on" }, { state }), everything).title).toBe(title);
  });
});

describe("the steps", () => {
  it("offers a group first to a flag that reaches no device", () => {
    expect(steps(reachOf(flag({}), everything))).toEqual({
      primary: "Turn on for a group",
      more: ["Turn on for a device", "Create a schedule"],
    });
  });

  it("offers a schedule first once groups have it, and a percentage by hand", () => {
    expect(steps(reachOf(flag({ groups: { lab: "on" } }), everything))).toEqual({
      primary: "Create a schedule",
      more: ["Turn on for a group", "Turn on for a percentage"],
    });
  });

  it("raises the percentage, then every device", () => {
    const offered = reachOf(flag({ all_devices: "25%" }), everything);
    expect(steps(offered)).toEqual({
      primary: "Turn on for a percentage",
      more: ["Turn on for every device", "Create a schedule", "Freeze"],
    });
    expect(offered.primary?.note).toBe("now 25%");
  });

  it("offers to close a flag that every device has confirmed, kept first", () => {
    expect(steps(reachOf(flag({ all_devices: "on" }), { ...everything, done: true }))).toEqual({
      primary: "Close as kept",
      more: ["Close as dropped"],
    });
  });

  it("offers no close before every device has confirmed it", () => {
    const offered = reachOf(flag({ all_devices: "on" }), { ...everything, counts: counted() });
    expect(steps(offered)).toEqual({ primary: undefined, more: ["Freeze"] });
    expect(offered.why).toBe("It is on for every device. Once each has confirmed it, close it.");
  });

  it("names the groups and devices set off on a flag on for every device, and offers to close it as it is", () => {
    const offered = reachOf(flag({ all_devices: "on", groups: { field: "off" }, devices: { "sensor-1": "off" } }), {
      ...everything,
      counts: counted(),
    });
    expect(offered.title).toBe("On for every device, except 1 group and 1 device");
    expect(offered.why).toBe("Its settings for 1 group and 1 device keep it off there, so it never reaches every device. Clear them, or close it as it is.");
    expect(steps(offered)).toEqual({ primary: undefined, more: ["Close as kept", "Close as dropped", "Freeze"] });
  });

  it.each([
    ["the person can't read devices", undefined, "You can't see devices, so whether each has confirmed it is not shown here. Close it once they have."],
    [
      "a standing exclusion holds some",
      counted({ standing: [{ by: "standing", group: "returns", devices: 3 }] }),
      "A standing exclusion keeps it off on 3 devices that declare it. Close it once the rest have confirmed it.",
    ],
    ["no device declares it", counted({ on_for: 0 }), "No device declares it yet, so none has confirmed it."],
  ] as const)("says why closing waits on a flag on for every device where %s, and offers it", (_, counts, why) => {
    const offered = reachOf(flag({ all_devices: "on" }), { ...everything, counts: counts as Offers["counts"] });
    expect(offered.why).toBe(why);
    expect(steps(offered)).toEqual({ primary: undefined, more: ["Close as kept", "Close as dropped", "Freeze"] });
  });

  it("says how many devices reverted a flag on for every device", () => {
    const offered = reachOf(flag({ all_devices: "on" }), {
      ...everything,
      counts: counted({ reverted: { devices: 2, reset: 2, failure: 0, lost_contact: 0 } }),
    });
    expect(offered.why).toBe("2 devices reverted it. Find out why and retry them, then close it.");
    expect(steps(offered)).toEqual({ primary: undefined, more: ["Freeze"] });
  });

  it("says a frozen flag on every device is frozen on every device", () => {
    const at = { by: "Ada Admin", at: 0 } as unknown as NonNullable<Flag["frozen"]>;
    expect(reachOf(flag({ all_devices: "on" }, { frozen: at }), everything).title).toBe("Frozen on every device");
  });

  it("holds the steps back while the schedules are read", () => {
    const offered = reachOf(flag({ groups: { lab: "on" } }), { ...everything, schedules: { creates: false, loading: true } });
    expect(offered.pending).toBe(true);
    expect(steps(offered)).toEqual({ primary: undefined, more: [] });
  });

  it("offers unfreezing a frozen flag, and no rollout", () => {
    const at = { by: "Ada Admin", at: 0 } as unknown as NonNullable<Flag["frozen"]>;
    const offered = reachOf(flag({ all_devices: "10%" }, { frozen: at }), everything);
    expect(steps(offered)).toEqual({ primary: "Unfreeze", more: ["Disable", "Close as dropped"] });
    expect(offered.more[0]?.warning).toBe(true);
    expect(offered.held).toEqual({ kind: "frozen", by: "Ada Admin", at: 0, says: expect.stringContaining("given to no other") as string });
  });

  it("offers enabling a disabled flag, and no rollout", () => {
    const at = { by: "Sam Okafor", at: 0 } as unknown as NonNullable<Flag["disabled"]>;
    const offered = reachOf(flag({ groups: { lab: "on" } }, { disabled: at }), everything);
    expect(steps(offered)).toEqual({ primary: "Enable", more: ["Close as dropped"] });
    expect(offered.held?.kind).toBe("disabled");
    expect(offered.held?.says).toContain("Off on every device");
  });

  it.each(["kept", "dropped"] as const)("offers no primary step on a flag closed as %s, but reopening and disabling", (state) => {
    const offered = reachOf(flag({ all_devices: "on" }, { state }), { ...everything, declaring: 1204 });
    expect(steps(offered)).toEqual({ primary: undefined, more: ["Reopen", "Disable"] });
    expect(offered.why).toBe("1,204 devices still run firmware with its check. Nothing is left to do here until they update.");
  });

  it("says a flag closed as kept and then disabled is off, and offers enabling it", () => {
    const at = { by: "Sam Okafor", at: 0 } as unknown as NonNullable<Flag["disabled"]>;
    const offered = reachOf(flag({}, { state: "kept", disabled: at }), everything);
    expect(offered.title).toBe("Closed as kept, disabled");
    expect(offered.held).toEqual({
      kind: "disabled",
      by: "Sam Okafor",
      at: 0,
      says: "It is disabled, so it stays off until it is enabled. It is then on for every device that declares it.",
    });
    expect(steps(offered).more).toEqual(["Reopen", "Enable"]);
  });

  it("says when no device runs firmware with a closed flag's check", () => {
    expect(reachOf(flag({}, { state: "dropped" }), { ...everything, declaring: 0 }).why).toBe("No device runs firmware with its check any more.");
  });

  it("marks the steps the header offers too, so that each is told apart by the flag's name", () => {
    const at = { by: "Ada Admin", at: 0 } as unknown as NonNullable<Flag["frozen"]>;
    const offered = reachOf(flag({ all_devices: "10%" }, { frozen: at }), everything);
    expect(offered.primary?.named).toBe(true);
    expect(reachOf(flag({}), everything).primary?.named).toBeFalsy();
  });
});

describe("the steps a person may take", () => {
  it("offers a viewer none", () => {
    for (const settings of [{}, { groups: { lab: "on" } }, { all_devices: "25%" }, { all_devices: "on" }]) {
      expect(steps(reachOf(flag(settings), viewer))).toEqual({ primary: undefined, more: [] });
    }
    expect(steps(reachOf(flag({}, { state: "kept" }), viewer))).toEqual({ primary: undefined, more: [] });
  });

  it("tells someone offered no step who takes them, not what to do next", () => {
    for (const settings of [{}, { groups: { lab: "on" } }, { all_devices: "25%" }, { all_devices: "on" }]) {
      expect(reachOf(flag(settings), viewer).why).toBe("Its owners and admins decide what happens to it.");
    }
    expect(reachOf(flag({}), everything).why).toBe("Start small: a group whose devices someone watches.");
  });

  it("tells them so on a frozen or disabled flag and under a running schedule, and keeps what holds it", () => {
    const at = { by: "Ada Admin", at: 0 } as unknown as NonNullable<Flag["frozen"]>;
    const frozen = reachOf(flag({ all_devices: "10%" }, { frozen: at }), viewer);
    expect(frozen.why).toBe("Its owners and admins decide what happens to it.");
    expect(frozen.held?.kind).toBe("frozen");
    const disabled = reachOf(flag({ groups: { lab: "on" } }, { disabled: at }), viewer);
    expect(disabled.why).toBe("Its owners and admins decide what happens to it.");
    expect(disabled.held?.kind).toBe("disabled");
    const scheduled = reachOf(flag({ all_devices: "25%" }), { ...viewer, schedules: { creates: false, live: schedule() } });
    expect(scheduled.why).toBe("Its owners and admins decide what happens to it.");
    expect(scheduled.schedule).toBeDefined();
  });

  it("tells them how many devices still run a closed flag's check", () => {
    expect(reachOf(flag({ all_devices: "on" }, { state: "kept" }), { ...viewer, declaring: 2 }).why).toBe(
      "2 devices still run firmware with its check. Nothing is left to do here until they update.",
    );
  });

  it.each([
    ["groups only", { ...NONE, addGroup: true, setGroup: () => true }, {}, "Turn on for a group", []],
    ["devices only", { ...NONE, setDevice: true }, {}, "Turn on for a device", []],
    ["all devices only", { ...NONE, setAll: true }, { groups: { lab: "on" } }, "Turn on for a percentage", []],
    ["all devices only", { ...NONE, setAll: true }, { all_devices: "25%" }, "Turn on for a percentage", ["Turn on for every device"]],
    ["groups only", { ...NONE, addGroup: true, setGroup: () => true }, { all_devices: "25%" }, undefined, []],
  ] as const)("offers someone who may set %s only what they may: %j", (_, may, settings, primary, more) => {
    expect(steps(reachOf(flag(settings), { may, closes: false, setsAll: false, done: false }))).toEqual({ primary, more });
  });

  it("offers closing as kept only to someone who may set all devices", () => {
    const closes = { may: NONE, closes: true, setsAll: false, done: true };
    expect(steps(reachOf(flag({ all_devices: "on" }), closes))).toEqual({ primary: "Close as dropped", more: [] });
  });

  it("offers reopening only to someone who may set all devices", () => {
    expect(steps(reachOf(flag({}, { state: "kept" }), { may: NONE, closes: true, setsAll: false, done: false })).more).toEqual([]);
  });

  it("offers no schedule step where schedules are not read", () => {
    expect(steps(reachOf(flag({ groups: { lab: "on" } }), { ...everything, schedules: undefined }))).toEqual({
      primary: "Turn on for a group",
      more: ["Turn on for a percentage"],
    });
  });
});

describe("a schedule on the bar", () => {
  it("says the step of a running schedule and that a change by hand pauses it", () => {
    const offered = reachOf(flag({ all_devices: "25%" }), { ...everything, schedules: { creates: true, live: schedule() } });
    expect(offered.schedule).toBe(
      "The schedule standard is at step 2 of 3 (25%). It goes to 100% once 95% of the devices it is on for have confirmed the flag.",
    );
    expect(offered.why).toBe("The schedule raises it. A change by hand pauses the schedule.");
    expect(steps(offered)).toEqual({
      primary: "Turn on for a percentage",
      more: ["Pause the schedule", "Turn on for every device", "Freeze"],
    });
  });

  it("offers to resume a paused schedule", () => {
    const paused = schedule({ state: "paused", reason: "paused by Ada Admin" });
    const offered = reachOf(flag({ all_devices: "25%" }), { ...everything, schedules: { creates: true, live: paused } });
    expect(offered.schedule).toBe("The schedule standard is paused at step 2 of 3 (25%): paused by Ada Admin.");
    expect(steps(offered).more).toContain("Resume the schedule");
    expect(steps(offered).more).not.toContain("Pause the schedule");
  });

  it("names the group a schedule is for", () => {
    const offered = reachOf(flag({ groups: { lab: "25%" } }), {
      ...everything,
      schedules: { creates: true, live: schedule({ group: "lab", schedule_template: null }) },
    });
    expect(offered.schedule).toMatch(/^The schedule for the group lab is at step 2 of 3 \(25%\)\./);
    expect(steps(offered).more).toContain("Pause the schedule");
    expect(steps(offered).primary).not.toBe("Create a schedule");
  });

  it("offers pausing only to someone who may set where the schedule sets", () => {
    const offered = reachOf(flag({ all_devices: "25%" }), {
      may: { ...NONE, addGroup: true },
      closes: false,
      setsAll: false,
      done: false,
      schedules: { creates: false, live: schedule() },
    });
    expect(steps(offered).more).not.toContain("Pause the schedule");
    expect(offered.schedule).toBeDefined();
  });

  it("offers no schedule to a flag held still", () => {
    const at = { by: "Ada Admin", at: 0 } as unknown as NonNullable<Flag["frozen"]>;
    const offered = reachOf(flag({ groups: { lab: "on" } }, { frozen: at }), everything);
    expect(steps(offered).more).not.toContain("Create a schedule");
  });
});
