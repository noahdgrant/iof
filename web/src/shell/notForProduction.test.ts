import { expect, it } from "vitest";

import { notForProduction } from "./notForProduction.ts";

it("shows the banner only where the server says the install is not for production", () => {
  expect(notForProduction("true")).toBe(true);
});

// The page as Vite serves it in development still holds the placeholder.
it.each([undefined, "", "false", "__NOT_FOR_PRODUCTION__"])("shows no banner for %s", (said) => {
  expect(notForProduction(said)).toBe(false);
});
