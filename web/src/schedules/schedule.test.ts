import { expect, it } from "vitest";

import { duration, limitOf, liveFirst, rule, shareOf, stepOf, why, type Schedule } from "./schedule.ts";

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
