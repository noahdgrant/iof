import { expect, it } from "vitest";

import { returnable, signInPage } from "./back.ts";

it.each(["/", "/flags", "/?q=a", "/flags?q=a&project=b"])("returns to %s", (path) => {
  expect(returnable(path)).toBe(path);
});

it.each([undefined, "", "/ui/flags", "/v1/flags", "//evil.example", "/\\evil.example", "https://evil.example/flags"])(
  "does not return to %s",
  (path) => {
    expect(returnable(path)).toBeUndefined();
  },
);

it("carries the page to come back to", () => {
  expect(signInPage("/flags?q=a")).toBe("/sign-in?back=%2Fflags%3Fq%3Da");
});
