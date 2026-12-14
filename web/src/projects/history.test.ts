import { expect, it } from "vitest";

import { didToInstall, type Entry } from "./history.ts";

const did = (action: string, detail: object) => didToInstall({ action, detail } as Entry, (id) => (id === 2 ? "Vic Viewer" : undefined));

it("says each change to the install in words", () => {
  expect(did("create_project", { name: "meters" })).toBe("created the project meters");
  expect(did("create_key", { name: "root", id: 4 })).toBe("created the install admin key root");
  expect(did("set_install_admin", { id: 2, install_admin: true })).toBe("made Vic Viewer an install admin");
  expect(did("set_install_admin", { id: 9, install_admin: false })).toBe("removed person 9 as an install admin");
  expect(did("set_plugin_enabled", { name: "schedules", enabled: false })).toBe("turned the plugin schedules off");
  expect(did("set_plugin_maximum", {})).toBe("set plugin maximum");
});
