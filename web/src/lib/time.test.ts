import { expect, it } from "vitest";

import { utc } from "./time.ts";

it("shows a time in UTC", () => {
  expect(utc(1_764_633_600_000)).toBe("2025-12-02 00:00:00 UTC");
});
