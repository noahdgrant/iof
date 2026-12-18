/** The plugins whose own pages offer their project-wide actions, so they have no generic place
 * of their own (design/ui.md, "A plugin's place"), each with the path of its page in the rail
 * (shell/rail.ts), whose label names it. */
export const WITH_PAGES_OF_ITS_OWN: Readonly<Record<string, string>> = { "rollout-schedules": "/schedules" };
