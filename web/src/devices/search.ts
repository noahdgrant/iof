/** What a device list's URL asks for, and the API query for it (IOF-318). */
import { one, PAGE_SIZE, text, type ListSearch } from "../lib/search.ts";

/** The server's health of a device, and its words. */
export const HEALTH = { ok: "Healthy", reverted: "Reverted a flag", refused: "Refused its flag set" } as const;
type Health = keyof typeof HEALTH;

export const SORTS = ["id", "-id", "last_check_in", "-last_check_in"] as const;

export interface DevicesSearch extends ListSearch {
  health?: Health;
  firmware?: string;
  hardware?: string;
  group?: string;
  /** A custom field and its value, `site=oslo`. */
  field?: string;
  sort?: (typeof SORTS)[number];
}

/** The URL's query, less what the API would refuse. */
export function devicesSearch(given: Record<string, unknown>): DevicesSearch {
  const field = text(given.field);
  return {
    project: text(given.project),
    q: text(given.q),
    health: one(["ok", "reverted", "refused"], given.health),
    firmware: text(given.firmware),
    hardware: text(given.hardware),
    group: text(given.group),
    field: field !== undefined && /^[^=]+=./.test(field) ? field : undefined,
    sort: one(SORTS, given.sort),
    cursor: text(given.cursor),
  };
}

/** The query of `GET /v1/devices` for the page the URL asks for. */
export const devicesQuery = ({ q, health, firmware, hardware, group, field, sort, cursor }: DevicesSearch) => ({
  limit: PAGE_SIZE,
  q,
  health,
  firmware,
  hardware,
  group,
  field,
  sort,
  cursor,
});

/** Whether the URL asks for fewer than every device. */
export const filtered = ({ q, health, firmware, hardware, group, field }: DevicesSearch) =>
  Boolean(q || health || firmware || hardware || group || field);
