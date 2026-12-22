import { expect, it } from "vitest";

import {
  above,
  barred,
  draftOf,
  duration,
  ladder,
  limitOf,
  liveFirst,
  lowering,
  pausesOn,
  resumes,
  rule,
  settingNow,
  shareNow,
  shareOf,
  stepOf,
  why,
  type Schedule,
} from "./schedule.ts";

it("says a wait in the largest unit that keeps it whole", () => {
  expect([0, 1, 90, 3600, 5400, 172800].map(duration)).toEqual(["0 seconds", "1 second", "90 seconds", "1 hour", "90 minutes", "2 days"]);
});

it("makes a step of what is typed only once it is whole", () => {
  expect(stepOf({ percent: "25", wait: "2", unit: "hours" })).toEqual({ percent: 25, wait_seconds: 7200 });
  for (const wrong of [{ percent: "" }, { percent: "101" }, { percent: "2.5" }, { wait: "" }, { wait: "-1" }]) {
    expect(stepOf({ percent: "25", wait: "2", unit: "hours", ...wrong })).toBeUndefined();
  }
});

it("tells no revert limit from one that is not a number, and a share from none", () => {
  expect([limitOf(" "), limitOf("0"), limitOf("few")]).toEqual([null, 0, undefined]);
  expect([shareOf("0"), shareOf("100"), shareOf(""), shareOf("101")]).toEqual([0, 100, undefined, undefined]);
});

it("says what a step needs, and whether reverts pause it", () => {
  expect(rule({ confirmed_percent: 90, revert_limit: 1 })).toBe("90% must confirm · pauses past 1 revert");
  expect(rule({ confirmed_percent: 0, revert_limit: null })).toBe("0% must confirm · no revert limit");
});

it("lists the schedules that are over last", () => {
  const given = ["done", "paused", "stopped", "running"].map((state) => ({ state }) as Schedule);
  expect(liveFirst(given).map(({ state }) => state)).toEqual(["paused", "running", "done", "stopped"]);
});

it("says what is left of a step's wait, then what the plugin says", () => {
  const running = { state: "running", step: 1, steps: [{ percent: 5, wait_seconds: 86400 }], since: 0, waiting: "waiting for 90%", reason: "" };
  const at = (hours: number, given: object = {}) => why({ ...running, ...given } as Schedule, hours * 3_600_000);
  expect(at(0)).toBe("Waits another 1 day");
  expect(at(1.5)).toBe("Waits another 23 hours");
  expect(at(25)).toBe("Waiting for 90%");
  expect(at(1, { state: "paused", reason: "paused by Ada" })).toBe("Paused by Ada");
});

it("says what is set now where a schedule is created, and measures its first step against that", () => {
  const set = (all_devices: string | null, groups = {}) => ({ settings: { all_devices, groups, devices: {} } });
  expect(settingNow(set("25%"), "")).toBe("It is set to 25% for all devices now.");
  expect(settingNow(set(null), "lab")).toBe("It has no setting for the group lab now.");
  expect(settingNow(set("on"), "lab")).toBe("It has no setting for the group lab now, so the one for all devices, on, decides.");
  expect([shareNow(set("on"), "lab"), shareNow(set("on", { lab: "10%" }), "lab"), shareNow(set(null), "")]).toEqual([100, 10, 0]);
});

it("creates no schedule for a flag that is closed, disabled or frozen", () => {
  const flag = { name: "new-ui", state: "active", disabled: null, frozen: null } as Parameters<typeof barred>[0];
  expect(barred(flag)).toBeUndefined();
  expect(barred({ ...flag, state: "kept" })).toBe("new-ui is closed, so no schedule can be created.");
  expect(barred({ ...flag, disabled: {} as never })).toContain("disabled");
  expect(barred({ ...flag, frozen: {} as never })).toContain("Unfreeze it first");
});

it("says what a resumed schedule sets next, and when reverts pause one", () => {
  const steps = [10, 50].map((percent) => ({ percent, wait_seconds: 3600 }));
  expect(resumes({ step: 1, steps, confirmed_percent: 90 })).toContain("Its next step then sets 50%, once 90% of");
  expect(resumes({ step: 2, steps, confirmed_percent: 90 })).toContain("It is at its last step");
  expect(pausesOn(1)).toBe("It pauses itself once more than 1 device has reverted the flag.");
  expect(pausesOn(null)).toContain("never pauses itself");
});

it("says a schedule template's steps in one line, the last with no wait of its own", () => {
  expect(
    ladder([
      { percent: 10, wait_seconds: 86400 },
      { percent: 50, wait_seconds: 3600 },
      { percent: 100, wait_seconds: 0 },
    ]),
  ).toBe("10% for 1 day, then 50% for 1 hour, then 100%");
  expect(ladder([{ percent: 100, wait_seconds: 60 }])).toBe("100% for 1 minute");
});

it("shows a schedule template's step as a form holds it, the wait in its largest whole unit", () => {
  expect(draftOf({ percent: 10, wait_seconds: 86400 })).toEqual({ percent: "10", wait: "1", unit: "days" });
  expect(draftOf({ percent: 50, wait_seconds: 5400 })).toEqual({ percent: "50", wait: "90", unit: "minutes" });
  expect(draftOf({ percent: 100, wait_seconds: 0 })).toEqual({ percent: "100", wait: "0", unit: "seconds" });
  expect(stepOf(draftOf({ percent: 25, wait_seconds: 7200 }))).toEqual({ percent: 25, wait_seconds: 7200 });
});

it("copies a schedule template's steps above the current step's percent into an edit", () => {
  const steps = [10, 25, 50, 100].map((percent) => ({ percent, wait_seconds: 60 }));
  expect(above({ steps }, 25).map(({ percent }) => percent)).toEqual([50, 100]);
  expect(above({ steps }, 100)).toEqual([]);
});

it("names the later steps that lower the share from the current step's", () => {
  const steps = [10, 50, 5, 50, 20, 100].map((percent) => ({ percent, wait_seconds: 0 }));
  // At step 2, of 50%: step 1 is taken, and steps 3 and 5 set less.
  expect(lowering(steps, 2)).toEqual([3, 5]);
  expect(lowering(steps, 6)).toEqual([]);
});
