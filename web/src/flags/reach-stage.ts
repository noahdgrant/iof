/** How far a flag reaches, from IoF's own states, and the next step from there (design/ui.md,
 * "A flag's page"). A team's own stages are not IoF's, so none are here. */
import { count, devicesWord } from "../lib/count.ts";
import { confirmedBy, placeOf, targetOf, type Schedule } from "../schedules/schedule.ts";
import type { DeviceCounts } from "./cells.tsx";
import { isOn, type Flag } from "./describe.ts";
import type { May } from "./rules.tsx";

/** The stages in order: no device, some groups or devices, a percentage of every device,
 * every device, then closed as kept or dropped. */
export const STAGES = ["none", "groups", "percent", "every", "closed"] as const;
export type Stage = (typeof STAGES)[number];

export type StepId =
  | "add-group"
  | "add-device"
  | "rollout"
  | "all-on"
  | "keep"
  | "drop"
  | "freeze"
  | "unfreeze"
  | "enable"
  | "disable"
  | "reopen"
  | "create-schedule"
  | "pause-schedule"
  | "resume-schedule";

export interface Step {
  id: StepId;
  words: string;
  /** A short word on the step, such as where the share is now. */
  note?: string;
  /** It takes the flag from devices. */
  warning?: boolean;
  /** The header offers it too, under the same words. */
  named?: boolean;
}

/** What the person may do and what is known of the flag, which decide the steps offered. */
export interface Offers {
  may: May;
  /** They may close the flag. */
  closes: boolean;
  /** They may set the flag for all devices everywhere, which closing as kept and reopening need. */
  setsAll: boolean;
  /** Every device it is on for has confirmed it, under the rules it has now. */
  done: boolean;
  /** The flag's state across its devices, where the person may read devices. */
  counts?: Pick<DeviceCounts, "on_for" | "reverted" | "standing">;
  /** How many devices still declare a closed flag, where that is known. */
  declaring?: number;
  /** The flag's schedules, where the rollout schedules plugin is on and the person reads them:
   * whether they may create one, and the one that still moves or can. While they are read,
   * `loading` holds the steps back, so that none is offered that then moves. */
  schedules?: { creates: boolean; live?: Schedule; loading?: boolean };
}

export interface Reach {
  stage: Stage;
  title: string;
  /** Why the steps offered come next. */
  why: string;
  /** What holds the flag still, by whom and when, and what that means. */
  held?: { kind: "frozen" | "disabled"; by: string; at: number; says: string };
  /** Where a schedule has the flag, and what it does next. */
  schedule?: string;
  primary?: Step;
  more: Step[];
  /** The steps wait for the flag's schedules to be read. */
  pending?: boolean;
}

const WORDS: Record<StepId, Omit<Step, "id" | "note">> = {
  "add-group": { words: "Turn on for a group" },
  "add-device": { words: "Turn on for a device" },
  rollout: { words: "Turn on for a percentage" },
  "all-on": { words: "Turn on for every device" },
  keep: { words: "Close as kept" },
  drop: { words: "Close as dropped" },
  freeze: { words: "Freeze", named: true },
  unfreeze: { words: "Unfreeze", named: true },
  enable: { words: "Enable", named: true },
  disable: { words: "Disable", warning: true, named: true },
  reopen: { words: "Reopen", named: true },
  "create-schedule": { words: "Create a schedule" },
  "pause-schedule": { words: "Pause the schedule" },
  "resume-schedule": { words: "Resume the schedule" },
};

const full = (value: string | null | undefined) => value === "on" || value === "100%";
const reaches = (value: string | null | undefined) => value !== null && value !== undefined && value !== "off" && value !== "0%";

/** The flag as its settings have it, whatever holds it still. */
const settled = (flag: Flag): Flag => ({ ...flag, disabled: null, frozen: null });

/** Where the flag's settings reach. A frozen or disabled flag stays where they reach. */
export function stageOf(flag: Flag): Stage {
  if (flag.state !== "active") return "closed";
  const all = flag.settings.all_devices;
  if (full(all)) return "every";
  if (reaches(all)) return "percent";
  return isOn(settled(flag)) ? "groups" : "none";
}

/** The groups and devices whose settings reach some devices: `2 groups and 1 device`. */
function named({ settings }: Flag): string | undefined {
  const groups = Object.values(settings.groups).filter(reaches).length;
  const devices = Object.values(settings.devices).filter(reaches).length;
  const parts = [
    groups > 0 && `${groups} ${groups === 1 ? "group" : "groups"}`,
    devices > 0 && `${devices} ${devicesWord(devices)}`,
  ].filter(Boolean);
  return parts.length ? parts.join(" and ") : undefined;
}

/** The groups and devices set off or to 0%, which the setting for all devices does not reach. */
function excepted({ settings }: Flag): string | undefined {
  const groups = Object.values(settings.groups).filter((value) => !reaches(value)).length;
  const devices = Object.values(settings.devices).filter((value) => !reaches(value)).length;
  const parts = [
    groups > 0 && `${groups} ${groups === 1 ? "group" : "groups"}`,
    devices > 0 && `${devices} ${devicesWord(devices)}`,
  ].filter(Boolean);
  return parts.length ? parts.join(" and ") : undefined;
}

/** Where the settings reach, in a few words: `2 groups`, `25% of devices`. */
function place(flag: Flag, stage: Stage): string {
  if (stage === "every") return "every device";
  if (stage === "percent") return `${flag.settings.all_devices} of devices`;
  return named(flag) ?? "no device";
}

function title(flag: Flag, stage: Stage): string {
  if (flag.state !== "active") return `Closed as ${flag.state}${flag.disabled ? ", disabled" : ""}`;
  if (flag.disabled) return "Disabled: off on every device";
  if (flag.frozen) return stage === "every" ? "Frozen on every device" : `Frozen at ${place(flag, stage)}`;
  if (stage === "none") return "On for no device yet";
  if (stage === "percent") {
    const also = named(flag);
    return `On for ${place(flag, stage)}${also ? `, and ${also}` : ""}`;
  }
  const except = stage === "every" ? excepted(flag) : undefined;
  return `On for ${place(flag, stage)}${except ? `, except ${except}` : ""}`;
}

/** Where a schedule has the flag, in a sentence. */
function scheduled(schedule: Schedule): string {
  const { group, steps, step, state, schedule_template: template, confirmed_percent: share, reason } = schedule;
  const name = ["The schedule", template, group !== null && `for ${targetOf(group)}`].filter(Boolean).join(" ");
  if (state === "paused") return `${name} is paused at ${placeOf(schedule)}${reason ? `: ${reason}` : ""}.`;
  const next = steps[step];
  return `${name} is at ${placeOf(schedule)}. ${next ? `It goes to ${next.percent}% once ${confirmedBy(share)}.` : "It is at its last step."}`;
}

/** What the person is offered on the flag, as it stands. */
export function reachOf(flag: Flag, offers: Offers): Reach {
  const { may, closes, setsAll, done, declaring, schedules, counts } = offers;
  const stage = stageOf(flag);
  // A closed flag can still be disabled, which keeps it off however it was closed.
  const held = flag.state === "active" ? (flag.disabled ?? flag.frozen) : flag.disabled;
  const live = schedules?.live;
  // A schedule sets where its group is, or all devices.
  const movesSchedule = live && (live.group === null ? may.setAll : may.setGroup(live.group));
  const allowed: Record<StepId, boolean> = {
    "add-group": may.addGroup,
    "add-device": may.setDevice,
    rollout: may.setAll,
    "all-on": may.setAll,
    keep: closes && setsAll,
    drop: closes,
    freeze: may.freeze,
    unfreeze: may.freeze,
    enable: may.disable,
    disable: may.disable,
    reopen: closes && setsAll,
    "create-schedule": !held && !live && (schedules?.creates ?? false),
    "pause-schedule": Boolean(movesSchedule) && live?.state === "running",
    "resume-schedule": Boolean(movesSchedule) && live?.state === "paused",
  };

  let why: string;
  let order: StepId[];
  // Whether the first step offered is the one to take next, or only one of several.
  let lead = true;
  if (stage === "closed") {
    lead = false;
    why =
      declaring === undefined
        ? "A device that runs firmware with its check gets what older firmware gets, until it updates."
        : declaring === 0
          ? "No device runs firmware with its check any more."
          : `${count(declaring)} ${devicesWord(declaring)} still ${declaring === 1 ? "runs" : "run"} firmware with its check. Nothing is left to do here until they update.`;
    order = ["reopen", flag.disabled ? "enable" : "disable"];
  } else if (flag.disabled) {
    why = "Fixed? Enable it and choose again who gets it. Not worth fixing? Drop it.";
    order = ["enable", "drop"];
  } else if (flag.frozen) {
    why = "Find out why it was frozen. Then unfreeze it so the settings decide again, or drop it.";
    order = ["unfreeze", "disable", "drop"];
  } else if (stage === "none") {
    why = "Start small: a group whose devices someone watches.";
    order = ["add-group", "add-device", "create-schedule"];
  } else if (stage === "groups") {
    why = live?.state === "running"
      ? "The schedule raises it. A change by hand pauses the schedule."
      : allowed["create-schedule"]
      ? "Widen it in steps: a schedule raises its share while devices confirm it."
      : "Widen it: a share of every device, then more.";
    order = ["create-schedule", "add-group", "rollout", "pause-schedule", "resume-schedule"];
  } else if (stage === "percent") {
    why =
      live?.state === "running"
        ? "The schedule raises it. A change by hand pauses the schedule."
        : live?.state === "paused"
          ? "The schedule is paused. Resume it, or raise the share by hand."
          : "Raise it while devices confirm it, then turn it on for every device.";
    order = ["rollout", "pause-schedule", "resume-schedule", "all-on", "create-schedule", "freeze"];
  } else if (done) {
    why = "It works everywhere it can. Close it, then ship firmware without its check.";
    order = ["keep", "drop"];
  } else {
    lead = false;
    // What keeps it from being rolled out, so that closing waits for nothing: closing is then
    // offered as it is.
    const except = excepted(flag);
    const standing = (counts?.standing ?? []).reduce((sum, each) => sum + each.devices, 0);
    const blocked = except
      ? `Its settings for ${except} keep it off there, so it never reaches every device. Clear them, or close it as it is.`
      : !counts
        ? "You can't see devices, so whether each has confirmed it is not shown here. Close it once they have."
        : standing > 0
          ? `A standing exclusion keeps it off on ${count(standing)} ${devicesWord(standing)} that declare it. Close it once the rest have confirmed it.`
          : counts.on_for === 0
            ? "No device declares it yet, so none has confirmed it."
            : undefined;
    if (blocked) {
      why = blocked;
      order = ["keep", "drop", "freeze"];
    } else if (counts && counts.reverted.devices > 0) {
      const reverted = counts.reverted.devices;
      why = `${count(reverted)} ${devicesWord(reverted)} reverted it. Find out why and retry ${reverted === 1 ? "it" : "them"}, then close it.`;
      order = ["freeze"];
    } else {
      why = "It is on for every device. Once each has confirmed it, close it.";
      order = ["freeze"];
    }
  }

  const offered = order
    .filter((id) => allowed[id])
    .map((id): Step => ({ id, ...WORDS[id], ...(id === "rollout" && stage === "percent" ? { note: `now ${flag.settings.all_devices}` } : {}) }));
  const [first, ...rest] = offered;
  const kind = flag.disabled ? "disabled" : "frozen";
  const says =
    kind === "frozen"
      ? "On for the devices that had it, and given to no other, whatever the settings say."
      : flag.state === "kept"
        ? "It is disabled, so it stays off until it is enabled. It is then on for every device that declares it."
        : flag.state === "dropped"
          ? "Off on every device."
          : "Off on every device, whatever its settings say. Enabling it clears them, unless the server is configured to restore them.";
  // Until the schedules are read, the steps that hang on them are not known.
  const pending = Boolean(schedules?.loading) && flag.state === "active" && !held;
  // Advice to take a step is no use to someone offered none, such as a member on another
  // team's flag: they are told who takes them instead.
  if (flag.state === "active" && offered.length === 0 && !pending) why = "Its owners and admins decide what happens to it.";
  return {
    stage,
    title: title(flag, stage),
    why,
    held: held
      ? {
          kind,
          by: held.by,
          at: held.at,
          says,
        }
      : undefined,
    schedule: live && flag.state === "active" ? scheduled(live) : undefined,
    primary: lead && !pending ? first : undefined,
    more: pending ? [] : lead ? rest : offered,
    pending,
  };
}
