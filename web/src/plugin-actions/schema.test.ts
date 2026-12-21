import { describe, expect, it } from "vitest";

import { bodyOf, draftOf, formOf, viewOf, type Draft, type Schema } from "./schema.ts";

/** A field of each kind, as a plugin's action on a flag's page might take them. */
const TUNE: Schema = {
  type: "object",
  required: ["flag", "count"],
  properties: {
    flag: { type: "string", format: "iof-flag", title: "Flag" },
    group: { type: "string", format: "iof-group", title: "Group" },
    note: { type: "string", title: "Note", description: "Any words", default: "hello" },
    count: { type: "integer", title: "Count", default: 3 },
    share: { type: "number", title: "Share" },
    loud: { type: "boolean", title: "Loud", default: false },
    quiet: { type: "boolean" },
    speed: { type: "string", title: "Speed", enum: ["slow", "fast"], default: "slow" },
    level: { type: "integer", enum: [1, 2] },
    tags: { type: "array", title: "Tags", items: { type: "string" } },
    steps: {
      type: "array",
      title: "Steps",
      items: {
        type: "object",
        required: ["percent"],
        properties: { percent: { type: "integer", title: "Percent" }, wait_seconds: { type: "integer", title: "Wait" } },
      },
    },
    extra: {},
    window: { type: "object", title: "Window", properties: { from: { type: "integer" }, to: { type: "integer" } } },
  },
};

describe("the form of an action", () => {
  it("has a field of the kind each property's schema says, labelled by its title or name", () => {
    const fields = formOf(TUNE, "project");
    expect(fields.map(({ name, label, field }) => [name, label, field.kind])).toEqual([
      ["flag", "Flag", "flag"],
      ["group", "Group", "group"],
      ["note", "Note", "text"],
      ["count", "Count", "integer"],
      ["share", "Share", "number"],
      ["loud", "Loud", "boolean"],
      ["quiet", "quiet", "boolean"],
      ["speed", "Speed", "choice"],
      ["level", "level", "choice"],
      ["tags", "Tags", "list"],
      ["steps", "Steps", "list"],
      ["extra", "extra", "json"],
      ["window", "Window", "object"],
    ]);
    const steps = fields.find(({ name }) => name === "steps")!.field;
    expect(steps.kind === "list" && steps.item.kind === "object" && steps.item.fields.map(({ name, required }) => [name, required])).toEqual([
      ["percent", true],
      ["wait_seconds", false],
    ]);
  });

  it("marks the required fields and gives the help", () => {
    const fields = formOf(TUNE, "project");
    expect(fields.filter(({ required }) => required).map(({ name }) => name)).toEqual(["flag", "count"]);
    expect(fields.find(({ name }) => name === "note")!.help).toBe("Any words");
  });

  it("leaves the flag out on a flag's page, where it is that flag", () => {
    expect(formOf(TUNE, "flag").map(({ name }) => name)).not.toContain("flag");
    expect(formOf(TUNE, "flag").map(({ name }) => name)).toContain("group");
  });

  it("takes a string's choices from the reading action its schema names, and sends the value", () => {
    const from = { action: "schedule-template-list", list: "schedule_templates", value: "name", label: "name" };
    const properties = { schedule_template: { type: "string" as const, title: "Schedule template", "iof-choices": from } };
    const fields = formOf({ type: "object", required: ["schedule_template"], properties }, "project");
    expect(fields.map(({ name, field }) => [name, field])).toEqual([["schedule_template", { kind: "choices", from }]]);
    expect(bodyOf(fields, { schedule_template: " standard " })).toEqual({ body: { schedule_template: "standard" }, wrong: [] });
    expect(bodyOf(fields, { schedule_template: "" }).wrong).toEqual(["Schedule template needs a value."]);
  });

  it("is empty for an action that takes nothing", () => {
    expect(formOf({ type: "object" }, "project")).toEqual([]);
  });

  it("starts from each default", () => {
    expect(draftOf(formOf(TUNE, "flag"))).toEqual({
      group: "",
      note: "hello",
      count: "3",
      share: "",
      loud: false,
      quiet: false,
      speed: "slow",
      level: "",
      tags: [],
      steps: [],
      extra: "",
      window: { from: "", to: "" },
    });
  });
});

describe("the body a form sends", () => {
  const fields = formOf(TUNE, "flag");
  const draft = (given: Record<string, Draft>) => ({ ...draftOf(fields), ...given });

  it("sends the defaults and what is filled, and nothing left blank", () => {
    expect(bodyOf(fields, draftOf(fields), "new-ui")).toEqual({
      body: { flag: "new-ui", note: "hello", count: 3, loud: false, speed: "slow" },
      wrong: [],
    });
  });

  it("sends numbers as numbers, choices as the schema has them, and lists and objects whole", () => {
    const { body, wrong } = bodyOf(
      fields,
      draft({
        group: " lab ",
        share: "0.5",
        quiet: true,
        level: "2",
        tags: ["a", "b"],
        steps: [
          { percent: "10", wait_seconds: "60" },
          { percent: "100", wait_seconds: "" },
        ],
        extra: '{"any": [1]}',
        window: { from: "1", to: "" },
      }),
      "new-ui",
    );
    expect(wrong).toEqual([]);
    expect(body).toEqual({
      flag: "new-ui",
      group: "lab",
      note: "hello",
      count: 3,
      share: 0.5,
      loud: false,
      quiet: true,
      speed: "slow",
      level: 2,
      tags: ["a", "b"],
      steps: [{ percent: 10, wait_seconds: 60 }, { percent: 100 }],
      extra: { any: [1] },
      window: { from: 1 },
    });
  });

  it("says what is missing or not of its kind", () => {
    const { wrong } = bodyOf(
      fields,
      draft({
        count: "",
        share: "half",
        tags: [""],
        steps: [
          { percent: "1.5", wait_seconds: "" },
          { percent: "", wait_seconds: "" },
        ],
        extra: "{",
      }),
      "new-ui",
    );
    expect(wrong).toEqual([
      "Count needs a value.",
      "Share must be a number.",
      "Tags 1 needs a value.",
      "Percent must be a whole number.",
      "Percent needs a value.",
      "extra is not JSON.",
    ]);
  });

  it("sends a flag typed on the plugin's page as typed", () => {
    const project = formOf(TUNE, "project");
    expect(bodyOf(project, { ...draftOf(project), flag: "fast-boot" }).body.flag).toBe("fast-boot");
    expect(bodyOf(project, draftOf(project)).wrong).toEqual(["Flag needs a value."]);
  });
});

describe("a result", () => {
  const ANSWER: Schema = {
    type: "object",
    properties: {
      action: { type: "string", title: "Action" },
      body: { type: "object", title: "Body" },
      ran: { type: "array", title: "Ran", items: { type: "string" } },
    },
  };

  it("shows an object as facts under the schema's labels, in its order, then what it does not name", () => {
    expect(viewOf(ANSWER, { other: true, action: "tune", body: { count: 3 } })).toEqual({
      kind: "facts",
      facts: [
        { label: "Action", view: { kind: "plain", text: "tune" } },
        { label: "Body", view: { kind: "facts", facts: [{ label: "count", view: { kind: "plain", text: "3" } }] } },
        { label: "other", view: { kind: "plain", text: "Yes" } },
      ],
    });
  });

  it("shows a list of objects as a table, with columns from the items' properties", () => {
    const schema: Schema = {
      type: "array",
      items: { type: "object", properties: { percent: { type: "integer", title: "Percent" }, wait: { type: "integer", title: "Wait" } } },
    };
    expect(
      viewOf(schema, [
        { percent: 10, wait: 60 },
        { percent: 100, tags: ["a", "b"], more: { a: 1 } },
      ]),
    ).toEqual({
      kind: "table",
      columns: ["Percent", "Wait", "tags", "more"],
      rows: [
        [
          { kind: "plain", text: "10" },
          { kind: "plain", text: "60" },
          { kind: "plain", text: "" },
          { kind: "plain", text: "" },
        ],
        [
          { kind: "plain", text: "100" },
          { kind: "plain", text: "" },
          { kind: "plain", text: "a, b" },
          { kind: "json", text: '{"a":1}' },
        ],
      ],
    });
  });

  it("shows scalars plainly, a list of them as a list, and anything else as JSON", () => {
    expect(viewOf({}, "done")).toEqual({ kind: "plain", text: "done" });
    expect(viewOf({}, null)).toEqual({ kind: "plain", text: "None" });
    expect(viewOf({}, false)).toEqual({ kind: "plain", text: "No" });
    expect(viewOf({}, [])).toEqual({ kind: "plain", text: "None" });
    expect(viewOf({}, ["a", 1])).toEqual({ kind: "list", items: ["a", "1"] });
    expect(viewOf({}, [1, { a: 1 }])).toEqual({ kind: "json", text: '[\n  1,\n  {\n    "a": 1\n  }\n]' });
  });
});
