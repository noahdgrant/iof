/** Webhooks and their deliveries in words (design/webhooks.md). */
import type { components } from "../api/schema";
import type { Kind } from "../components/ui/badge.tsx";
import { EVENT_TYPES, type EventType } from "../lib/events.ts";

export type Webhook = components["schemas"]["Webhook"];
export type Delivery = components["schemas"]["Delivery"];

/** The URL's host, which names the webhook where its path and query, which can hold a
 * token, should not stand: a page's title is kept in the browser's history. */
export const host = (url: string) => new URL(url).host;

export const chosen = (events: EventType[]) => (events.length === EVENT_TYPES.length ? "Every event" : events.join(", "));

/** How long until a time, in the words of `ago`. */
function until(at: number, now: number): string {
  const left = Math.round((at - now) / 1000);
  if (left <= 0) return "now";
  if (left < 60) return `in ${left} s`;
  if (left < 3600) return `in ${Math.floor(left / 60)} min`;
  const hours = Math.floor(left / 3600);
  return `in ${hours} ${hours === 1 ? "hour" : "hours"}`;
}

/** What became of a delivery so far. */
export function outcome(delivery: Delivery, now = Date.now()): { kind: Kind; words: string; detail: string | undefined } {
  const { state, attempts, error, response_status: status, next_attempt_at: next } = delivery;
  if (state === "delivered") {
    return { kind: "good", words: "Delivered", detail: status === null ? undefined : `the receiver answered ${status}` };
  }
  if (state === "failed") return { kind: "crit", words: "Failed", detail: error ?? undefined };
  if (attempts === 0) return { kind: "neutral", words: "Waiting", detail: undefined };
  const again = next === null ? "" : ` Next attempt ${until(next, now)}.`;
  return { kind: "warn", words: "Retrying", detail: `${error ?? "no answer"}.${again}` };
}
