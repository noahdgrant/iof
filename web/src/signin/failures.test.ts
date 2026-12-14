import { expect, it } from "vitest";

import { failure } from "./failures.ts";

it("says nothing when no sign-in failed", () => {
  expect(failure(undefined)).toBeUndefined();
});

it("says why a sign-in failed", () => {
  expect(failure("refused")).toBe("The identity provider refused the sign-in.");
});

it.each(["call 555 for help", "constructor", "toString"])("never shows the text of a link: %s", (code) => {
  expect(failure(code)).toBe("The sign-in did not finish.");
});
