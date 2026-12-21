/** The rail's pages under their headings, in the order design/ui.md gives them. Each is
 * named here once; it becomes a link when its area adds the route (routes.ts), and until
 * then is marked as not built. */
import type { Session } from "../api/client.ts";
import { admin, may } from "../lib/person.ts";

export interface RailPage {
  to: string;
  /** The route's parameters, for a page of one thing such as a plugin's place. */
  params?: Record<string, string>;
  label: string;
  /** Who is shown it, where that is not everyone. */
  shown?: (session: Session) => boolean;
  /** A plugin's page of its own, which goes among the plugins' places under Release. */
  plugin?: true;
}

const systemAdmin = (session: Session) => session.system_admin;

export const RAIL: { heading: string; pages: RailPage[] }[] = [
  {
    heading: "Release",
    pages: [
      { to: "/flags", label: "Flags" },
      { to: "/flag-templates", label: "Flag templates", shown: (session) => may(session, "flag-templates.manage") },
      { to: "/stale", label: "Stale flags", shown: (session) => may(session, "devices.read") },
      { to: "/schedules", label: "Rollout schedules", shown: (session) => session.schedules, plugin: true },
    ],
  },
  {
    heading: "Fleet",
    pages: [
      { to: "/devices", label: "Devices" },
      { to: "/device-fields", label: "Device fields", shown: ({ level }) => level !== null },
      { to: "/groups", label: "Groups" },
    ],
  },
  {
    heading: "Govern",
    pages: [
      { to: "/standards", label: "Standards", shown: ({ level }) => level !== null },
      { to: "/history", label: "History", shown: (session) => may(session, "change-log.read") },
      { to: "/access", label: "Access", shown: (session) => may(session, "people.manage") || may(session, "keys.manage") },
      { to: "/teams", label: "Teams" },
      { to: "/webhooks", label: "Webhooks", shown: admin },
      { to: "/decision-hooks", label: "Decision hooks", shown: admin },
      { to: "/project-settings", label: "Project settings", shown: admin },
    ],
  },
  {
    heading: "Help",
    pages: [
      { to: "/docs", label: "Docs" },
      { to: "/release-notes", label: "Release notes" },
    ],
  },
  {
    heading: "Install",
    pages: [
      { to: "/plugins", label: "Plugins", shown: systemAdmin },
      { to: "/projects", label: "Projects", shown: systemAdmin },
    ],
  },
];

/** The rail's sections as the person is shown them. Under Release the built-in pages come
 * first, then the plugins': the pages of those that have their own, and the `places` of the
 * others that offer the person project-wide actions, together by title. */
export function railFor(session: Session, places: RailPage[]) {
  return RAIL.map(({ heading, pages }) => {
    const shown = pages.filter((page) => page.shown?.(session) ?? true);
    if (heading !== "Release") return { heading, pages: shown };
    const plugins = [...shown.filter(({ plugin }) => plugin), ...places].sort((a, b) => a.label.localeCompare(b.label));
    return { heading, pages: [...shown.filter(({ plugin }) => !plugin), ...plugins] };
  });
}

/** The pages the person is shown, of those whose area is built: `built` holds their paths. */
export const pagesFor = (session: Session, built: object, places: RailPage[] = []) =>
  railFor(session, places)
    .flatMap(({ pages }) => pages)
    .filter((page) => page.to in built);
