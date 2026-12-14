import { expect, it } from "vitest";

import { EVENT_TYPES } from "../lib/events.ts";
import { chosen, host, outcome, type Delivery } from "./describe.ts";

const queued: Delivery = {
  event_id: "evt_1",
  type: "flag.disabled",
  state: "pending",
  attempts: 0,
  created_at: 1000,
  last_attempt_at: null,
  next_attempt_at: 1000,
  response_status: null,
  error: null,
};

it("says how a delivery went", () => {
  expect(outcome(queued, 2000)).toEqual({ kind: "neutral", words: "Waiting", detail: undefined });
  const tried = { ...queued, attempts: 1, last_attempt_at: 2000, error: "cannot reach the receiver: refused" };
  expect(outcome({ ...tried, next_attempt_at: 92_000 }, 2000)).toEqual({
    kind: "warn",
    words: "Retrying",
    detail: "cannot reach the receiver: refused. Next attempt in 1 min.",
  });
  expect(outcome({ ...tried, next_attempt_at: 32_000 }, 2000).detail).toContain("Next attempt in 30 s.");
  expect(outcome({ ...tried, next_attempt_at: 1000 }, 2000).detail).toContain("Next attempt now.");
  expect(outcome({ ...tried, state: "failed", next_attempt_at: null }, 2000)).toEqual({
    kind: "crit",
    words: "Failed",
    detail: "cannot reach the receiver: refused",
  });
  expect(outcome({ ...tried, state: "delivered", next_attempt_at: null, error: null, response_status: 204 }, 2000)).toEqual({
    kind: "good",
    words: "Delivered",
    detail: "the receiver answered 204",
  });
});

it("names a webhook by its host, and says which events it gets", () => {
  expect(host("https://hooks.example.net:8443/iof?token=secret")).toBe("hooks.example.net:8443");
  expect(chosen(["flag.disabled", "plugin"])).toBe("flag.disabled, plugin");
  expect(chosen(EVENT_TYPES)).toBe("Every event");
});
