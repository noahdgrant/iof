import { expect, it } from "vitest";

import { asking, direction, one, own, sortedBy, text, type ListSearch } from "./search.ts";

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

it("keeps the lists of one page apart in its URL", () => {
  const read = (given: Record<string, unknown>): ListSearch => ({
    project: text(given.project),
    q: text(given.q),
    sort: one(["name", "-name"], given.sort),
    cursor: text(given.cursor),
  });
  const url = { project: "meters", q: "ada", cursor: "p2", keys_q: "ci", keys_sort: "-name", keys_cursor: "k2" };
  expect(read(own(undefined, url))).toEqual({ project: "meters", q: "ada", sort: undefined, cursor: "p2" });
  expect(read(own("keys", url))).toEqual({ project: "meters", q: "ci", sort: "-name", cursor: "k2" });

  // What one asks for leaves the other where it was.
  expect(asking(read, "keys", url, { q: "cd", cursor: undefined })).toEqual({ ...url, keys_q: "cd", keys_cursor: undefined });
  expect(asking(read, undefined, url, { sort: "-name" })).toEqual({ ...url, sort: "-name" });
  // What the API would refuse goes from the URL.
  expect(asking(read, "keys", { keys_sort: "age" }, { q: "cd" }).keys_sort).toBeUndefined();
});
