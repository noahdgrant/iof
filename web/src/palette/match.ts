/** What of the things the palette already knows fits what is typed. */
import type { Offer } from "./offers.ts";

const words = (typed: string) => typed.toLowerCase().split(/\s+/).filter(Boolean);

/** Whether each word typed is in the text. */
export const holds = (typed: string, text: string) => words(typed).every((word) => text.toLowerCase().includes(word));

/** Whether a change fits. One of many alike, such as a row's, takes a word of what it does:
 * the name of a flag alone finds the flag, and not each change to it. */
export function fits(typed: string, { label, of }: Pick<Offer, "label" | "of">): boolean {
  if (of === undefined) return holds(typed, label);
  return words(typed).some((word) => label.toLowerCase().includes(word)) && holds(typed, `${label} ${of}`);
}
