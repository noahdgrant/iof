import { expect, it } from "vitest";

import { definitions, groupsMade } from "./fields.ts";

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
