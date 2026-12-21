import { expect, it } from "vitest";

import { creation, definitions, draftOf, edited, groupsMade, NEW, readOf, withChoice } from "./fields.ts";

it("reads which fields make groups, and how many", () => {
  const fields = definitions({
    device: ["site", "tier", "zone"],
    flag: ["ticket"],
    connector: ["site", "tier"],
    makes_groups: { site: { max_groups: 20 }, tier: {} },
  });
  expect(fields.map(groupsMade)).toEqual(["One for each value, up to 20", "One for each value", "No", "No"]);
  expect(fields[0]).toMatchObject({ makesGroups: true, maxGroups: 20 });
});

it("reads each field's choices", () => {
  const fields = definitions({
    device: ["channel", "tier"],
    flag: ["state", "ticket"],
    reported: ["channel"],
    choices: { device: { tier: ["standard", "vip"] }, flag: { state: ["open", "done"] } },
  });
  expect(fields.map(({ choices }) => choices)).toEqual([undefined, ["standard", "vip"], ["open", "done"], undefined]);
});

it("adds a typed choice once, trimmed, and nothing for an empty one", () => {
  expect(withChoice(["standard"], " vip ")).toEqual(["standard", "vip"]);
  const choices = ["standard", "vip"];
  expect(withChoice(choices, "vip")).toBe(choices);
  expect(withChoice(choices, "  ")).toBe(choices);
});

it("lists the fields of devices or of flags alone", () => {
  const defined = { device: ["site", "modem"], flag: ["ticket"], versions: ["modem"] };
  expect(definitions(defined, "device").map(({ name }) => name)).toEqual(["site", "modem"]);
  expect(definitions(defined, "flag").map(({ name }) => name)).toEqual(["ticket"]);
});

it("creates a field with only what its source can have", () => {
  const typed = { ...NEW, name: " site ", choices: ["oslo"], groups: { makes: "each", max: "20" } } as const;
  expect(creation("flag", { ...NEW, name: "ticket" })).toEqual({
    on: "flag",
    name: "ticket",
    version: false,
    reported: false,
    connector: false,
    plugin: false,
    must_be_known: false,
  });
  expect(creation("device", { ...typed, choices: ["oslo"] })).toMatchObject({ name: "site", choices: ["oslo"] });
  const connector = creation("device", { ...typed, choices: ["oslo"], source: "connector", known: "required" });
  expect(connector).toMatchObject({ connector: true, must_be_known: true, makes_groups: true, max_groups: 20 });
  expect(connector).not.toHaveProperty("choices");
});

it("sends only what an edit changes, and takes off by name what the new source can't have", () => {
  const [tier, site] = definitions({
    device: ["tier", "site"],
    flag: [],
    connector: ["site"],
    makes_groups: { site: { max_groups: 20 } },
    choices: { device: { tier: ["standard", "vip"] } },
  });
  const [tierDraft, siteDraft] = [draftOf(tier!), draftOf(site!)];
  expect(edited(tier!, tierDraft)).toBeUndefined();
  expect(edited(tier!, { ...tierDraft, name: "plan", type: "version" })).toEqual({ name: "plan", version: true });
  expect(edited(tier!, { ...tierDraft, choices: ["vip", "standard"] })).toEqual({ choices: ["vip", "standard"] });
  // The API asks whether the value is required, so it is told even where it stays as it was.
  expect(edited(tier!, { ...tierDraft, source: "connector" })).toEqual({ connector: true, must_be_known: false, choices: [] });
  expect(edited(site!, { ...siteDraft, source: "plugin" })).toEqual({ connector: false, plugin: true });
  expect(edited(site!, { ...siteDraft, source: "operators" })).toEqual({ connector: false, makes_groups: false });
  expect(edited(site!, { ...siteDraft, groups: { makes: "each", max: "" } })).toEqual({ max_groups: null });
});

it("an edit says what it read of the field, every part of it", () => {
  const [site, tier] = definitions({
    device: ["site", "tier"],
    flag: [],
    connector: ["site"],
    must_be_known: ["site"],
    makes_groups: { site: { max_groups: 20 } },
    choices: { device: { tier: ["gold", "basic"] } },
  });
  expect(readOf(site!)).toEqual({
    version: false,
    reported: false,
    connector: true,
    plugin: false,
    must_be_known: true,
    makes_groups: true,
    max_groups: 20,
    choices: [],
  });
  expect(readOf(tier!)).toEqual({
    version: false,
    reported: false,
    connector: false,
    plugin: false,
    must_be_known: false,
    makes_groups: false,
    max_groups: null,
    choices: ["gold", "basic"],
  });
});
