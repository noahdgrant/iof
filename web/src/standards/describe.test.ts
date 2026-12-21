import { describe, expect, it } from "vitest";

import type { ScheduleTemplate } from "../schedules/schedule.ts";
import {
  withoutRollout,
  approvalLead,
  ASKED,
  askers,
  exclusionsEmpty,
  exclusionsLead,
  keepsOpen,
  labelled,
  NEVER_ASKED,
  rolloutOf,
  summary,
  timeout,
} from "./describe.ts";

describe("the approval part", () => {
  const hooks = [{ id: 3, url: "https://review.example/iof", timeout_ms: 5000, on_no_answer: "deny" as const }];
  const plugins = [{ plugin: "release-calendar", timeout_ms: 2000, on_no_answer: "allow" as const }];

  it("lists the hooks and then the plugins granted as one", () => {
    expect(askers(hooks, plugins)).toEqual([
      { name: "https://review.example/iof", id: 3, timeout_ms: 5000, on_no_answer: "deny" },
      { name: 'The decision hook of the plugin "release-calendar"', timeout_ms: 2000, on_no_answer: "allow" },
    ]);
    expect(timeout(5000)).toBe("5,000 ms");
  });

  it("says how many approve, that nothing does, or nothing of them to one who may not see them", () => {
    expect(approvalLead(askers(hooks, plugins))).toBe("2 decision hooks approve each change that can turn a flag on. Turning a flag off is never held back.");
    expect(approvalLead(askers(hooks, []))).toBe("1 decision hook approves each change that can turn a flag on. Turning a flag off is never held back.");
    expect(approvalLead([])).toBe("Nothing approves changes yet. Turning a flag off is never held back.");
    expect(approvalLead(undefined)).toBe("Decision hooks can approve each change that can turn a flag on. Turning a flag off is never held back.");
  });

  it("asks about what can turn a flag on, and never about what only moves devices toward off", () => {
    expect(ASKED).toContain("Turning a flag on, or raising its percentage, for any target");
    expect(ASKED).toContain("Removing a standing exclusion, or letting a device out of its group");
    expect(NEVER_ASKED).toContain("Adding a standing exclusion");
    expect(NEVER_ASKED).toContain("Groups and their devices, except letting one out of a standing exclusion's group");
    expect(ASKED).toContain("Removing a setting or a device, where its devices then get more of the flag");
    expect(NEVER_ASKED[1]).toMatch(/reopening one closed as kept$/);
    expect(NEVER_ASKED[0]).toBe("Turning a flag off, lowering its percentage, or narrowing its limits");
    expect(ASKED.filter((asked) => NEVER_ASKED.includes(asked))).toEqual([]);
  });
});

describe("the standing exclusions part", () => {
  it("counts the devices they hold where the person is shown it", () => {
    expect(exclusionsLead(2, 1250)).toMatch(/can't be closed as kept\. Together they hold 1,250 devices\.$/);
    expect(exclusionsLead(1, 1)).toMatch(/Together they hold 1 device\.$/);
    expect(exclusionsLead(2, undefined)).not.toContain("Together");
    expect(exclusionsLead(0, 0)).not.toContain("Together");
  });

  it("says to create a group first where there is none", () => {
    expect(exclusionsEmpty(0)).toEqual({
      before: "No standing exclusions, and no groups yet. Create a group in",
      after: "of the devices no flag may ever reach, then add it here.",
    });
    expect(exclusionsEmpty(3).before).toMatch(/^No standing exclusions\. Every flag reaches/);
    expect(exclusionsEmpty(3).after).toBeUndefined();
    expect(exclusionsEmpty(undefined).after).toBeUndefined();
  });

  it("counts the flags each keeps from closing as kept", () => {
    expect(keepsOpen(4)).toBe("4 flags");
    expect(keepsOpen(1)).toBe("1 flag");
    expect(keepsOpen(0)).toBe("0 flags");
  });
});

describe("the flag templates part", () => {
  const step = (percent: number, wait_seconds = 0) => ({ percent, wait_seconds });
  const cautious: ScheduleTemplate = {
    name: "cautious",
    steps: [step(1, 86400), step(100)],
    confirmed_percent: 95,
    revert_limit: 20,
    chosen_in: ["sensing", "radio"],
  };
  const standard: ScheduleTemplate = { name: "standard", steps: [step(100)], confirmed_percent: 90, revert_limit: null, chosen_in: [] };

  it("gives each template the schedule template the plugin says chooses it", () => {
    const rollout = rolloutOf([cautious, standard]);
    expect(rollout.get("sensing")?.scheduleTemplate?.name).toBe("cautious");
    expect(rollout.get("radio")?.scheduleTemplate?.name).toBe("cautious");
    expect(rollout.get("restart")).toBeUndefined();
    expect(rolloutOf([{ ...standard, chosen_in: undefined }]).size).toBe(0);
  });

  it("names a schedule template a rollout chooses that is gone as missing", () => {
    const rollout = rolloutOf([cautious], [{ name: "fast", chosen_in: ["restart"] }]);
    expect(rollout.get("restart")).toEqual({ missing: "fast" });
    expect(rollout.get("sensing")?.missing).toBeUndefined();
  });

  it("leaves the rollout out of what a template gives, and keeps any other plugin's attachment", () => {
    const rollout = { plugin: "rollout-schedules", name: "rollout", value: {} };
    const ticket = { plugin: "tickets", name: "rollout", value: {} };
    expect(withoutRollout({ attachments: [rollout, ticket] }).attachments).toEqual([ticket]);
  });

  it("splits what a template gives into its label and its value", () => {
    expect(labelled("Owners: team Sensing")).toEqual(["Owners", "team Sensing"]);
    expect(labelled("Group lab: on")).toEqual(["Group lab", "on"]);
    expect(labelled("Description: a: b")).toEqual(["Description", "a: b"]);
    expect(labelled("plain")).toEqual(["", "plain"]);
  });
});

describe("the summary strip", () => {
  const nothing = { exclusions: { groups: [], held: 0 }, required: false, templates: 0, asking: 0, scheduleTemplates: 0 };

  it("is hidden while no part has anything set up", () => {
    expect(summary(nothing)).toBeUndefined();
    expect(summary({ exclusions: undefined, required: undefined, templates: undefined, asking: undefined, scheduleTemplates: undefined })).toBeUndefined();
  });

  it("is shown once any part has something", () => {
    expect(summary({ ...nothing, asking: 1 })).toBeDefined();
    expect(summary({ ...nothing, required: true })).toBeDefined();
    expect(summary({ ...nothing, templates: 2 })).toBeDefined();
    expect(summary({ ...nothing, scheduleTemplates: 1 })).toBeDefined();
    expect(summary({ ...nothing, exclusions: { groups: ["lab"], held: 3 } })).toBeDefined();
  });

  it("says each part in a few words", () => {
    expect(
      summary({ exclusions: { groups: ["regulated-sites", "loaner-units"], held: 1250 }, required: true, templates: 3, asking: 2, scheduleTemplates: 3 }),
    ).toEqual([
      ["Never on", "1,250 devices in regulated-sites, loaner-units"],
      ["New flags start from", "A template, always"],
      ["Approved by", "2 decision hooks"],
      ["Rolled out by", "3 schedule templates"],
    ]);
    expect(
      summary({ exclusions: { groups: ["lab"], held: undefined }, required: false, templates: 1, asking: undefined, scheduleTemplates: undefined }),
    ).toEqual([
      ["Never on", "lab"],
      ["New flags start from", "A template, if chosen"],
      ["Approved by", "Not shown to you"],
    ]);
    expect(summary({ ...nothing, asking: 1 })).toEqual([
      ["Never on", "No group"],
      ["New flags start from", "Nothing: no templates"],
      ["Approved by", "1 decision hook"],
      ["Rolled out by", "0 schedule templates"],
    ]);
    expect(summary({ ...nothing, required: true, asking: 0 })?.[2]).toEqual(["Approved by", "No one: changes take effect at once"]);
  });
});
