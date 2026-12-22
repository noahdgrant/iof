/** A "•••" menu is only for an item a page lists that has no page of its own (design/ui.md,
 * "A page for each thing in a list"). Every list of things that have a page opens it from its row. */
import { readdirSync, readFileSync } from "node:fs";
import { join, relative } from "node:path";
import { describe, expect, it } from "vitest";

const here = import.meta.dirname;

const sources = (folder: string): string[] =>
  readdirSync(folder, { withFileTypes: true }).flatMap((entry) =>
    entry.isDirectory() ? sources(join(folder, entry.name)) : /\.tsx?$/.test(entry.name) ? [join(folder, entry.name)] : [],
  );

describe("the row menu", () => {
  it("is used only for a flag's schedules and a plugin's publishers", () => {
    const using = sources(here)
      .filter((file) => /row-menu\.tsx/.test(readFileSync(file, "utf8")))
      .map((file) => relative(here, file))
      .filter((file) => !file.endsWith(".test.ts"))
      .sort();
    expect(using).toEqual(["plugins/publishers.tsx", "schedules/SchedulesPage.tsx"]);
  });
});
