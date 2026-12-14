/** A change to the install, in words (design/projects.md, "Change logs"). */
import type { components } from "../api/schema";

export type Entry = components["schemas"]["LogEntry"];

interface Detail {
  name?: string;
  id?: number;
  install_admin?: boolean;
  enabled?: boolean;
}

/** What the entry did, to follow the name of who did it. `person` names a person by ID. */
export function didToInstall({ action, detail }: Entry, person: (id: number) => string | undefined): string {
  const { name, id = 0, install_admin, enabled } = detail as Detail;
  switch (action as string) {
    case "create_project":
      return `created the project ${name}`;
    case "create_key":
      return `created the install admin key ${name}`;
    case "revoke_key":
      return `revoked the install admin key with the ID ${id}`;
    case "set_install_admin": {
      const named = person(id) ?? `person ${id}`;
      return install_admin ? `made ${named} an install admin` : `removed ${named} as an install admin`;
    }
    case "install_plugin":
      return `installed the plugin ${name}`;
    case "update_plugin":
      return `updated the plugin ${name}`;
    case "remove_plugin":
      return `removed the plugin ${name}`;
    case "set_plugin_enabled":
      return `turned the plugin ${name} ${enabled ? "on" : "off"}`;
    case "set_plugin_grant":
      return `changed the grant of the plugin ${name}`;
    case "set_plugin_limits":
      return `changed the limits of the plugin ${name}`;
    case "set_plugin_settings":
      return `changed the settings of the plugin ${name}`;
    case "add_publisher":
      return `trusted the publisher ${name}`;
    case "remove_publisher":
      return `stopped trusting the publisher ${name}`;
    default:
      return action.replaceAll("_", " ");
  }
}
