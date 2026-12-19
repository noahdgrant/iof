/** The routes of every page in the frame. An area exports its own from its `routes.ts` and
 * adds a line here under its heading, so that work on two areas touches different lines.
 * The rail (shell/rail.ts) links to a page once it has a route here. */

// Flags
export * from "./flags/routes.ts";
// Rollout schedules
export * from "./schedules/routes.ts";
// Flag templates
export * from "./templates/routes.ts";
// Stale flags
export * from "./stale/routes.ts";
// Devices
export * from "./devices/routes.ts";
// Groups
export * from "./groups/routes.ts";
// Fields
export * from "./fields/routes.ts";
// Standards
export * from "./standards/routes.ts";
// Change log
export * from "./change-log/routes.ts";
// Access, teams and roles
export * from "./access/routes.ts";
export * from "./teams/routes.ts";
export * from "./roles/routes.ts";
// Webhooks and decision hooks
export * from "./hooks/routes.ts";
export * from "./webhooks/routes.ts";
// Project settings
export * from "./project-settings/routes.ts";
// Plugins, and the place of each in a project
export * from "./plugin-actions/routes.ts";
export * from "./plugins/routes.ts";
// Projects
export * from "./projects/routes.ts";
