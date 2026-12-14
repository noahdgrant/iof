/** Sizes and whole numbers, as pages write them and as people type them. */
import { count } from "./count.ts";

const UNITS = { GiB: 2 ** 30, MiB: 2 ** 20, KiB: 2 ** 10 };

/** A size, whole: what it says can be typed back. With `measured`, one that was measured
 * and not chosen, so it is rounded. */
export function bytes(size: number, measured = false): string {
  for (const [unit, of] of Object.entries(UNITS)) {
    if (size >= of && (measured || size % of === 0)) return `${count(Math.round((size / of) * 10) / 10)} ${unit}`;
  }
  return `${count(size)} ${size === 1 ? "byte" : "bytes"}`;
}

/** The size a person typed, such as "64 MiB" or a number of bytes, or nothing where it is
 * not a size above 0. */
export function bytesIn(typed: string): number | undefined {
  const [, number, unit = ""] = /^([\d,]+(?:\.\d+)?)\s*([a-z]*)$/i.exec(typed.trim()) ?? [];
  if (number === undefined) return undefined;
  const named = Object.entries(UNITS).find(([name]) => name.toLowerCase() === unit.toLowerCase())?.[1];
  const size = Number(number.replaceAll(",", "")) * (named ?? (/^(bytes?)?$/i.test(unit) ? 1 : NaN));
  return Number.isSafeInteger(size) && size > 0 ? size : undefined;
}

/** The whole number above 0 a person typed, or nothing. */
export function wholeIn(typed: string): number | undefined {
  const number = /^[\d,]+$/.test(typed.trim()) ? Number(typed.replaceAll(",", "")) : 0;
  return Number.isSafeInteger(number) && number > 0 ? number : undefined;
}

/** Why a form can't take a size or a time as typed, or false where it can, as where none is
 * typed. */
export const wrongSize = (typed: string) =>
  typed.trim() !== "" && bytesIn(typed) === undefined && "Type a size above 0 in KiB, MiB, GiB or bytes, such as 64 MiB.";
export const wrongTime = (typed: string) =>
  typed.trim() !== "" && wholeIn(typed) === undefined && "Type the milliseconds alone, as a whole number above 0.";
