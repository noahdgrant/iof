/** What a device list's URL asks for, and the API query for it (IOF-318). */
import { one, PAGE_SIZE, text, type ListSearch } from "../lib/search.ts";

/** The server's health of a device, and its words. */
export const HEALTH = { ok: "Healthy", reverted: "Reverted a flag", refused: "Refused its flag set" } as const;
type Health = keyof typeof HEALTH;

/** A state a device reports a flag in, and its words. */
export const REPORTED = { off: "Off", on_trial: "On trial", confirmed: "Confirmed", reverted: "Reverted" } as const;
type Reported = keyof typeof REPORTED;

export const SORTS = ["id", "-id", "last_check_in", "-last_check_in"] as const;

/** The units of a duration in the URL, such as `7d`, with their words and milliseconds. */
export const UNITS = {
  m: { words: "minutes", length: 60_000 },
  h: { words: "hours", length: 3_600_000 },
  d: { words: "days", length: 86_400_000 },
} as const;
export type Unit = keyof typeof UNITS;

const DURATION = /^0*([1-9][0-9]*)([mhd])$/;

/** The parts of a duration, or nothing where it is not one. */
export function parts(duration: string | undefined): { amount: string; unit: Unit } | undefined {
  const [, amount, unit] = DURATION.exec(duration ?? "") ?? [];
  return amount === undefined ? undefined : { amount, unit: unit as Unit };
}

/** The time a duration before `now`, in Unix milliseconds. */
function before(duration: string | undefined, now: number): number | undefined {
  const given = parts(duration);
  return given && Math.max(0, now - Number(given.amount) * UNITS[given.unit].length);
}

export interface DevicesSearch extends ListSearch {
  health?: Health;
  firmware?: string;
  hardware?: string;
  /** Devices that have not checked in for this long, `7d`. The URL holds the duration and not
   * a time, so a link opened later still means it. */
  silent_for?: string;
  /** Devices that have checked in within this long. */
  seen_within?: string;
  group?: string;
  /** A custom field and its value, `site=oslo`. */
  field?: string;
  /** Devices whose last report has this flag, in `state` when it is given. */
  flag?: string;
  state?: Reported;
  sort?: (typeof SORTS)[number];
}

/** The URL's query, less what the API would refuse. */
export function devicesSearch(given: Record<string, unknown>): DevicesSearch {
  const field = text(given.field);
  const flag = text(given.flag);
  return {
    project: text(given.project),
    q: text(given.q),
    health: one(["ok", "reverted", "refused"], given.health),
    firmware: text(given.firmware),
    hardware: text(given.hardware),
    silent_for: parts(text(given.silent_for)) && text(given.silent_for),
    seen_within: parts(text(given.seen_within)) && text(given.seen_within),
    group: text(given.group),
    field: field !== undefined && /^[^=]+=./.test(field) ? field : undefined,
    flag,
    // The server takes a state only with a flag.
    state: flag === undefined ? undefined : one(["off", "on_trial", "confirmed", "reverted"], given.state),
    sort: one(SORTS, given.sort),
    cursor: text(given.cursor),
  };
}

/** The query of `GET /v1/devices` for the page the URL asks for, at the time `now`. */
export const devicesQuery = (
  { q, health, firmware, hardware, silent_for, seen_within, group, field, flag, state, sort, cursor }: DevicesSearch,
  now = Date.now(),
) => ({
  limit: PAGE_SIZE,
  q,
  health,
  firmware: firmware === undefined ? undefined : [firmware],
  hardware: hardware === undefined ? undefined : [hardware],
  where: field === undefined ? undefined : [field],
  checked_in_before: before(silent_for, now),
  checked_in_after: before(seen_within, now),
  group,
  flag,
  state,
  sort,
  cursor,
});

/** Whether the URL asks for fewer than every device. */
export const filtered = ({ q, health, firmware, hardware, silent_for, seen_within, group, field, flag }: DevicesSearch) =>
  Boolean(q || health || firmware || hardware || silent_for || seen_within || group || field || flag);
