import { expect, it } from "vitest";

import { areas, permissionWords } from "./permissions.ts";

it("puts each permission under one heading", () => {
  expect(areas(["devices.read", "change-log.read", "flags.disable", "groups.manage", "keys.manage"])).toEqual([
    { heading: "Flags", permissions: ["flags.disable"] },
    { heading: "Devices and groups", permissions: ["devices.read", "groups.manage"] },
    { heading: "Project", permissions: ["change-log.read", "keys.manage"] },
  ]);
  expect(areas(["flags.set"])).toHaveLength(1);
});

it("says what a permission allows, and names one it does not know", () => {
  expect(permissionWords("flags.disable")).toBe("Disable and enable flags");
  expect(permissionWords("standing-exclusions.manage")).toBe("Add and remove standing exclusions");
  expect(permissionWords("flags.later")).toBe("flags.later");
});
