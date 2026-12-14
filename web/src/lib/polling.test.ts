import { QueryClient } from "@tanstack/react-query";
import { expect, it } from "vitest";

import { refreshInterval } from "./polling.ts";

it("reads again as often as the server says, once it has said", () => {
  const queries = new QueryClient();
  expect(refreshInterval(queries)).toBe(false);

  queries.setQueryData(["session", "meters"], { refresh_seconds: 30 });

  expect(refreshInterval(queries)).toBe(30_000);
});

it("waits no longer than a timer can, which would run at once", () => {
  const queries = new QueryClient();

  queries.setQueryData(["session", undefined], { refresh_seconds: 10_000_000 });

  expect(refreshInterval(queries)).toBe(2_147_483_647);
});
