import { expect, it } from "vitest";

import type { Session } from "../api/client.ts";
import { RAIL } from "./rail.ts";

it("shows the stale flags to those who may read devices, as the API does", () => {
  const stale = RAIL.flatMap(({ pages }) => pages).find(({ to }) => to === "/stale")!;
  const shown = (permissions: string[]) => stale.shown?.({ permissions } as Session) ?? true;
  expect(shown(["devices.read"])).toBe(true);
  expect(shown(["flags.create"])).toBe(false);
});
