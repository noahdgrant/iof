import { describe, expect, it } from "vitest";

import { decided, health, healthDetail, pending, reported, setByOperators, type Device, type DeviceFlag } from "./describe.ts";

const flag = (given: Partial<DeviceFlag>): DeviceFlag => ({
  name: "new-ui",
  resolution: "off",
  level: null,
  state: null,
  confirmed_by_condition: false,
  waiting_for_restart: false,
  revert_reason: null,
  revert_number: null,
  retry: null,
  pending: false,
  ...given,
});

const device = (given: Partial<Device>): Device => ({
  id: "sensor-1",
  first_check_in: 1,
  last_check_in: 2,
  firmware_version: "1.4.0",
  hardware_revision: "rev-b",
  protocol_version: [1, 0],
  key_ids: [1],
  held_set: 1,
  full_report_requested: false,
  refusal: null,
  flags: [],
  unknown_flags: [],
  ...given,
});

describe("a device's health", () => {
  it("is the worst of what it reports", () => {
    const reverted = flag({ name: "fast-boot", state: "reverted" });
    expect(health(device({})).words).toBe("Healthy");
    expect(health(device({ flags: [flag({}), reverted] })).words).toBe("Reverted");
    const refused = device({ flags: [reverted], refusal: { set: 4, reason: "older" } });
    expect(health(refused).words).toBe("Refused");
  });

  it("says what stands behind it", () => {
    const named = (name: string) => flag({ name, state: "reverted" });
    expect(healthDetail(device({ flags: [named("a"), named("b")] }))).toBe("a, b");
    expect(healthDetail(device({ refusal: { set: 0, reason: "signature" } }))).toBe("no key it holds matches the signature");
    expect(healthDetail(device({ flags: [flag({ pending: true })] }))).toBe("1 change not applied yet");
    expect(healthDetail(device({ flags: [flag({ waiting_for_restart: true, pending: true })] }))).toBe("waiting for a restart");
    expect(healthDetail(device({}))).toBeUndefined();
  });
});

describe("a flag on a device", () => {
  it("is on or off for a reason", () => {
    expect(decided(flag({ resolution: "on", level: "group" }))).toEqual({ on: true, why: "The setting of a group it is in" });
    expect(decided(flag({ resolution: "off", level: "device" }))).toEqual({ on: false, why: "Its own setting" });
    expect(decided(flag({}))).toEqual({ on: false, why: "No rule turns it on" });
    expect(decided(flag({ level: "standing" }), "lab-rigs")).toEqual({ on: false, why: "The standing exclusion lab-rigs holds it" });
    expect(decided(flag({ level: "standing" }))).toEqual({ on: false, why: "A standing exclusion holds it" });
    expect(decided(flag({ level: "missing_field" }))).toEqual({ on: false, why: "It has no value for a field that must be known" });
    expect(decided(flag({ resolution: "outside_firmware_limits", level: "all_devices" })).on).toBe(false);
    expect(decided(flag({ resolution: "outside_firmware_limits", level: "all_devices" })).why).toBe(
      "Its firmware is outside the flag's limits, or its agent is too old for them",
    );
    expect(decided(flag({ resolution: "disabled" })).why).toBe("The flag is disabled");
  });

  it("is as the device last reported it", () => {
    expect(reported(flag({}))).toBeUndefined();
    expect(reported(flag({ state: "reverted", revert_reason: "lost_contact" }))).toMatchObject({ words: "Reverted", detail: "Lost contact" });
    expect(reported(flag({ state: "confirmed", confirmed_by_condition: true }))).toMatchObject({ detail: "By its condition" });
  });

  it("says what the device has yet to do", () => {
    expect(pending(flag({ resolution: "on", pending: true }))).toBe("Turns on at its next check-in");
    expect(pending(flag({ pending: true }))).toBe("Turns off at its next check-in");
    expect(pending(flag({ pending: true, waiting_for_restart: true }))).toBe("Waiting for a restart");
    expect(pending(flag({ state: "reverted", retry: 1 }))).toBe("Retry sent");
    expect(pending(flag({}))).toBeUndefined();
  });
});

it("gives an operator only the values operators set", () => {
  const given = device({
    fields: { site: "oslo", channel: "beta", tier: "vip", old: "1" },
    field_sources: { site: { source: "operator" }, channel: { source: "device" }, tier: { source: "connector" } },
  });
  expect(setByOperators(given)).toEqual({ site: "oslo", old: "1" });
});
