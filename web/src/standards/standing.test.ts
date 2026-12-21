import { describe, expect, it } from "vitest";

import { keptNote, previewed, previewSummary, type StandingPreview } from "./standing.ts";

const effect = (given: object = {}) => ({
  turns_on: 0,
  turns_off: 0,
  reverted: 0,
  on_trial: 0,
  not_yet_reported: 0,
  declaring: 5,
  versions: [],
  kept_off_now: [],
  kept_off_after: [],
  ...given,
});

const standing = (group: string, devices: number) => ({ by: "standing" as const, group, devices });

describe("what adding a standing exclusion does", () => {
  const preview: StandingPreview = {
    group: "lab-rigs",
    devices: 14,
    flags: [
      { flag: "new-ui", effect: effect({ turns_off: 12, kept_off_after: [standing("lab-rigs", 12)] }) },
      { flag: "fast-boot", effect: effect({ turns_off: 1, kept_off_after: [standing("lab-rigs", 1)] }), closed_as_kept: true },
    ],
    closed_as_kept: { flags: ["fast-boot"], note: "it keeps them off only while the devices' firmware still has the flag's check" },
  };

  it("says what it turns off of each flag, and why", () => {
    expect(previewed(preview, "add")).toEqual([
      { flag: "new-ui", says: "Turns it off for 12 devices, including 12 that the standing exclusion lab-rigs holds.", kept: false },
      { flag: "fast-boot", says: "Turns it off for 1 device, including 1 that the standing exclusion lab-rigs holds.", kept: true },
    ]);
  });

  it("says what the flags closed as kept that it reaches are left to", () => {
    expect(keptNote(preview.closed_as_kept!)).toBe(
      "fast-boot is closed as kept: it keeps them off only while the devices' firmware still has the flag's check.",
    );
    expect(keptNote({ flags: ["a", "b", "c"], note: "firmware that drops the check runs the behaviour" })).toBe(
      "a, b and c are closed as kept: firmware that drops the check runs the behaviour.",
    );
  });

  it("counts the flags and the devices the group holds", () => {
    expect(previewSummary(preview, "add")).toBe("The group holds 14 devices. Adding it turns 2 flags off for some of them at their next check-in.");
    expect(previewSummary({ ...preview, devices: 1, flags: preview.flags.slice(0, 1) }, "add")).toBe(
      "The group holds 1 device. Adding it turns 1 flag off for it at its next check-in.",
    );
  });

  it("says when it changes no device now", () => {
    expect(previewSummary({ group: "empty", devices: 0, flags: [] }, "add")).toBe(
      "The group holds no devices, so no flag changes now. A device that joins it gets every flag off.",
    );
    expect(previewSummary({ group: "lab-rigs", devices: 3, flags: [] }, "add")).toBe("The group holds 3 devices. No flag changes for them now.");
  });
});

describe("what removing a standing exclusion does", () => {
  const preview: StandingPreview = {
    group: "lab-rigs",
    devices: 14,
    flags: [{ flag: "new-ui", effect: effect({ turns_on: 5, kept_off_now: [standing("lab-rigs", 5)] }) }],
  };

  it("says what it turns on of each flag", () => {
    expect(previewed(preview, "remove")).toEqual([
      { flag: "new-ui", says: "Turns it on for 5 devices, including 5 that the standing exclusion lab-rigs holds.", kept: false },
    ]);
    const bare = { ...preview, flags: [{ flag: "new-ui", effect: effect({ turns_on: 1 }) }] };
    expect(previewed(bare, "remove")[0]!.says).toBe("Turns it on for 1 device.");
  });

  it("counts the flags it turns on", () => {
    expect(previewSummary(preview, "remove")).toBe("The group holds 14 devices. Removing it turns 1 flag on for some of them at their next check-in.");
    expect(previewSummary({ ...preview, flags: [] }, "remove")).toBe("The group holds 14 devices. No flag changes for them now.");
  });
});
