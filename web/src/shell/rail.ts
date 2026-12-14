/** The rail's pages under their headings, in the order design/ui.md gives them. Each is
 * named here once; it becomes a link when its area adds the route (routes.ts), and until
 * then is marked as not built. */
import type { Session } from "../api/client.ts";
import { admin, may, mayEverywhere } from "../lib/person.ts";

export interface RailPage {
  to: string;
  label: string;
  /** Who is shown it, where that is not everyone. */
  shown?: (session: Session) => boolean;
}

const installAdmin = (session: Session) => session.install_admin;

export const RAIL: { heading: string; pages: RailPage[] }[] = [
  {
    heading: "Release",
    pages: [
      { to: "/flags", label: "Flags" },
      { to: "/schedules", label: "Rollout schedules", shown: (session) => session.schedules },
      { to: "/stale", label: "Stale flags", shown: (session) => may(session, "devices.read") },
    ],
  },
  {
    heading: "Fleet",
    pages: [
      { to: "/devices", label: "Devices" },
      { to: "/groups", label: "Groups" },
      { to: "/fields", label: "Fields", shown: ({ role, groups }) => role !== null && groups === null },
    ],
  },
  {
    heading: "Govern",
    pages: [
      { to: "/change-log", label: "Change log", shown: (session) => mayEverywhere(session, "change-log.read") },
      { to: "/access", label: "Access", shown: (session) => may(session, "people.manage") || may(session, "keys.manage") },
      { to: "/teams", label: "Teams" },
      { to: "/roles", label: "Roles" },
      { to: "/webhooks", label: "Webhooks", shown: admin },
      { to: "/decision-hooks", label: "Decision hooks", shown: admin },
    ],
  },
  {
    heading: "Install",
    pages: [
      { to: "/plugins", label: "Plugins", shown: installAdmin },
      { to: "/projects", label: "Projects", shown: installAdmin },
    ],
  },
];

/** The pages the person is shown, of those whose area is built: `built` holds their paths. */
export const pagesFor = (session: Session, built: object) =>
  RAIL.flatMap(({ pages }) => pages).filter((page) => page.to in built && (page.shown?.(session) ?? true));
