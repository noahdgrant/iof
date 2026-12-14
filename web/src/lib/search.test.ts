import { expect, it } from "vitest";

import { direction, one, sortedBy, text } from "./search.ts";

it("sorts by a column, and the other way round at a second press", () => {
  expect(sortedBy("last_check_in", "id", "id")).toBe("id");
  expect(sortedBy("id", "id", "id")).toBe("-id");
  expect(sortedBy("-id", "id", "id")).toBe("id");
  // A URL that names no sort is in the list's own order.
  expect(sortedBy(undefined, "id", "id")).toBe("-id");
  expect(sortedBy(undefined, "last_check_in", "id")).toBe("last_check_in");
});

it("says which way round a column sorts the list", () => {
  expect(direction(undefined, "id", "id")).toBe("ascending");
  expect(direction("-id", "id", "id")).toBe("descending");
  expect(direction("-id", "last_check_in", "id")).toBeUndefined();
});

it("takes from the URL only what the API would", () => {
  expect(one(["ok", "refused"], "refused")).toBe("refused");
  expect(one(["ok", "refused"], "broken")).toBeUndefined();
  expect(text("")).toBeUndefined();
});
