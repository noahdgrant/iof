import { expect, it } from "vitest";

import { definitions, groupsMade, marks, noChoices, operatorsSet, withChoice } from "./fields.ts";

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

it("reads each field's choices, and which fields take them", () => {
  const fields = definitions({
    device: ["channel", "tier"],
    flag: ["state", "ticket"],
    reported: ["channel"],
    choices: { device: { tier: ["standard", "vip"] }, flag: { state: ["open", "done"] } },
  });
  expect(fields.map(({ choices }) => choices)).toEqual([undefined, ["standard", "vip"], ["open", "done"], undefined]);
  expect(fields.map(operatorsSet)).toEqual([false, true, true, true]);
  expect(fields.map(noChoices)).toEqual(["None: devices report its values", undefined, undefined, undefined]);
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

it("marks a field that holds a version or must be known", () => {
  const fields = definitions({ device: ["site", "modem", "tier"], flag: [], versions: ["modem"], must_be_known: ["modem", "tier"] });
  expect(fields.map(marks)).toEqual([[], ["Version", "Must be known"], ["Must be known"]]);
});
