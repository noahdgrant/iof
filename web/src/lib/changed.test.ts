import { expect, it } from "vitest";

import { changed } from "./changed.ts";

it("says what replacing a list adds and removes", () => {
  expect(changed(["a", "b"], ["b", "c", "d"])).toEqual({ removed: 1, words: "adds 2 and removes 1" });
  expect(changed([], ["a"])).toEqual({ removed: 0, words: "adds 1" });
  expect(changed(["a"], [])).toEqual({ removed: 1, words: "removes 1" });
  // The order it was picked in changes nothing.
  expect(changed(["a", "b"], ["b", "a"]).words).toBe("");
});
