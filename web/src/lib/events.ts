/** The events of design/webhooks.md, which a webhook or a plugin's grant chooses. */
import type { components } from "../api/schema";

export type EventType = components["schemas"]["EventType"];

/** Each event and when there is one, in the order the API keeps them. */
export const EVENTS: Record<EventType, string> = {
  "flag.created": "A flag is created",
  "flag.deleted": "A flag is deleted",
  "flag.limits_set": "A flag's limits change",
  "flag.setting_set": "A flag is set or cleared for all devices, a group or a device",
  "flag.retried": "A flag is retried",
  "flag.disabled": "A flag is disabled",
  "flag.enabled": "A flag is enabled again",
  "flag.frozen": "A flag is frozen",
  "flag.unfrozen": "A flag is unfrozen",
  "flag.state_set": "A flag is closed or reopened",
  "flag.attachment_set": "A plugin's attachment of a flag is set or removed",
  "device.flag_confirmed": "A device confirms a flag",
  "device.flag_reverted": "A device reverts a flag",
  "device.set_refused": "A device refuses its flag set",
  "device.first_check_in": "A device checks in for the first time",
  plugin: "Any plugin says something of its own",
};

export const EVENT_TYPES = Object.keys(EVENTS) as EventType[];
