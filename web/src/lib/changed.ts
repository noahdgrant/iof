import { count } from "./count.ts";

/** What replacing `before` with `after` does, "adds 2 and removes 1", or nothing. */
export function changed(before: Iterable<string>, after: Iterable<string>): { removed: number; words: string } {
  const [old, now] = [new Set(before), new Set(after)];
  const added = [...now].filter((each) => !old.has(each)).length;
  const removed = [...old].filter((each) => !now.has(each)).length;
  const words = [added > 0 && `adds ${count(added)}`, removed > 0 && `removes ${count(removed)}`].filter(Boolean).join(" and ");
  return { removed, words };
}
