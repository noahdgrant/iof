/** A flag's device counts in words. */
import type { components } from "../api/schema";
import { count, devicesWord } from "../lib/count.ts";

type Counts = Pick<components["schemas"]["FlagStatus"], "on_for" | "turning_off" | "on_trial"> & { reverted: { devices: number } };

/** What matters most of a flag's devices, for the line under its bar: how many it is on for,
 * then how many of those are on trial and how many devices reverted it. The bar shows what
 * devices last reported, so a flag that is off for all can have devices that still run it. */
export function healthWords({ on_for, turning_off, on_trial, reverted }: Counts): string {
  const trial = on_trial > 0 ? [`${count(on_trial)} on trial`] : [];
  const back = reverted.devices > 0 ? [`${count(reverted.devices)} reverted`] : [];
  if (on_for === 0 && turning_off > 0) return [`${count(turning_off)} still on`, ...trial, ...back].join(" · ");
  const off = turning_off > 0 ? [`${count(turning_off)} turning off`] : [];
  return [`${count(on_for)} ${devicesWord(on_for)}`, ...trial, ...back, ...off].join(" · ");
}
