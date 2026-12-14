/** A flag's device counts in words. */
import type { components } from "../api/schema";
import { count, devicesWord } from "../lib/count.ts";

type Counts = Pick<components["schemas"]["FlagStatus"], "on_for" | "turning_off"> & { reverted: { devices: number } };

/** What matters most of a flag's devices, for the line under its bar. The bar shows what
 * devices last reported, so a flag that is off for all can have devices that still run it. */
export function healthWords({ on_for, turning_off, reverted }: Counts): string {
  if (on_for === 0 && turning_off > 0) return `${count(turning_off)} still on`;
  if (reverted.devices > 0) return `${count(reverted.devices)} reverted`;
  const on = `${count(on_for)} ${devicesWord(on_for)}`;
  return turning_off > 0 ? `${on}, ${count(turning_off)} turning off` : on;
}
