import { expect, it } from "vitest";

import type { Session } from "../api/client.ts";
import { RAIL, standing } from "./rail.ts";

it("shows the stale flags to those who may read devices, as the API does", () => {
  const stale = RAIL.flatMap(({ pages }) => pages).find(({ to }) => to === "/stale")!;
  const shown = (permissions: string[]) => stale.shown?.({ permissions } as Session) ?? true;
  expect(shown(["devices.read"])).toBe(true);
  expect(shown(["flags.create"])).toBe(false);
});

it("shows an install admin as one, beside their role in the project", () => {
  const session = (given: Partial<Session>) => ({ install_admin: false, role: "admin", groups: null, own_flags: false, ...given }) as Session;
  expect(standing(session({ install_admin: true }))).toBe("install admin; admin in this project");
  expect(standing(session({}))).toBe("admin");
  expect(standing(session({ role: "operator", groups: ["lab"], own_flags: true }))).toBe("operator, limited to lab, own flags only");
});
