import { expect, it } from "vitest";

import { runs } from "./highlight.ts";

it("gives a shell command's tokens their kinds, the first word of each line a command", () => {
  const shown = runs('docker compose -f a.yaml up --build\niof flag set "new" on # turn it on\n', "sh");
  expect(shown.map((run) => run.text).join("")).toBe('docker compose -f a.yaml up --build\niof flag set "new" on # turn it on\n');
  const kinds = shown.filter((run) => run.kind).map((run) => [run.kind, run.text]);
  expect(kinds).toEqual([
    ["cmd", "docker"],
    ["flag", "-f"],
    ["flag", "--build"],
    ["cmd", "iof"],
    ["str", '"new"'],
    ["com", "# turn it on"],
  ]);
});

it("gives the tokens of another language the guides use their kinds", () => {
  const shown = runs('fn main() { let a = "x"; } // done\n', "rust");
  expect(shown).toContainEqual({ text: "fn", kind: "cmd" });
  expect(shown).toContainEqual({ text: '"x"', kind: "str" });
  expect(shown).toContainEqual({ text: "// done", kind: "com" });
  expect(runs('{"a": 1}', "json")).toContainEqual({ text: "1", kind: "flag" });
});

it("leaves code in an unknown language, or none, as one plain run", () => {
  expect(runs("a --b\n", undefined)).toEqual([{ text: "a --b\n" }]);
  expect(runs("a --b\n", "text")).toEqual([{ text: "a --b\n" }]);
  expect(runs("a --b\n", "mermaid")).toEqual([{ text: "a --b\n" }]);
  expect(runs("toString", "toString")).toEqual([{ text: "toString" }]);
});
