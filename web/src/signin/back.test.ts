import { expect, it } from "vitest";

import { returnable, signInPage } from "./back.ts";

it.each(["/ui/next", "/ui/next/flags", "/ui/next?q=a", "/ui/next/flags?q=a&project=b"])("returns to %s", (path) => {
  expect(returnable(path)).toBe(path);
});

it.each([undefined, "", "/ui/flags", "/ui/nextdoor", "//evil.example", "https://evil.example/ui/next"])(
  "does not return to %s",
  (path) => {
    expect(returnable(path)).toBeUndefined();
  },
);

it("carries the page to come back to", () => {
  expect(signInPage("/ui/next/flags?q=a")).toBe("/ui/next/sign-in?back=%2Fui%2Fnext%2Fflags%3Fq%3Da");
});
