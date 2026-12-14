import { expect, it } from "vitest";

import { isDark, named } from "./theme.ts";

it("takes only a theme's name as a choice", () => {
  expect(named("dark")).toBe("dark");
  expect(named("light")).toBe("light");
  expect(named("purple")).toBe("auto");
  expect(named(null)).toBe("auto");
});

it("follows the browser's preference until the person chooses", () => {
  expect(isDark("auto", true)).toBe(true);
  expect(isDark("auto", false)).toBe(false);
  expect(isDark("light", true)).toBe(false);
  expect(isDark("dark", false)).toBe(true);
});
