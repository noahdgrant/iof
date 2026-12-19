import { describe, expect, it } from "vitest";

import { offeredOf, type Declared } from "./attachments.ts";

const schema = { type: "object" as const, properties: { text: { type: "string" as const } } };
const declared = (plugin: string, name: string, on: boolean): Declared => ({ plugin, name, title: `${name} title`, schema, plugin_on: on });

describe("offeredOf", () => {
  it("offers each attachment a plugin on declares, with the value given", () => {
    const offered = offeredOf([declared("a", "rollout", true), declared("b", "note", true)], [{ plugin: "b", name: "note", value: { text: "hi" } }]);
    expect(offered.map(({ plugin, name, value }) => [plugin, name, value])).toEqual([
      ["a", "rollout", undefined],
      ["b", "note", { text: "hi" }],
    ]);
  });

  it("offers one whose plugin is off only where it is given, as off", () => {
    expect(offeredOf([declared("a", "rollout", false)], [])).toEqual([]);
    const [kept] = offeredOf([declared("a", "rollout", false)], [{ plugin: "a", name: "rollout", value: 1 }]);
    expect(kept).toMatchObject({ on: false, value: 1, title: "rollout title" });
  });

  it("keeps one no plugin declares now, with no schema", () => {
    const [kept] = offeredOf([], [{ plugin: "gone", name: "note", value: 2, title: null }]);
    expect(kept).toEqual({ plugin: "gone", name: "note", title: "note of gone", schema: undefined, on: false, value: 2 });
  });
});
