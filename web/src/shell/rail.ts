/** The rail's pages under their headings, in the order design/ui.md gives them. Each is
 * named here once; it becomes a link when its area adds the route (routes.ts), and until
 * then is marked as not built. */
import type { Session } from "../api/client.ts";
import { admin, may, mayEverywhere, mayUnlimited } from "../lib/person.ts";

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

const installAdmin = (session: Session) => session.install_admin;

export const RAIL: { heading: string; pages: RailPage[] }[] = [
  {
    heading: "Release",
    pages: [
      { to: "/flags", label: "Flags" },
      { to: "/flag-templates", label: "Flag templates", shown: (session) => mayUnlimited(session, "flag-templates.manage") },
      { to: "/stale", label: "Stale flags", shown: (session) => may(session, "devices.read") },
      { to: "/schedules", label: "Rollout schedules", shown: (session) => session.schedules, plugin: true },
    ],
  },
  {
    heading: "Fleet",
    pages: [
      { to: "/devices", label: "Devices" },
      { to: "/groups", label: "Groups" },
      { to: "/device-fields", label: "Device fields", shown: ({ role, groups }) => role !== null && groups === null },
    ],
  },
  {
    heading: "Govern",
    pages: [
      { to: "/standards", label: "Standards", shown: ({ role }) => role !== null },
      { to: "/change-log", label: "Change log", shown: (session) => mayEverywhere(session, "change-log.read") },
      { to: "/access", label: "Access", shown: (session) => may(session, "people.manage") || may(session, "keys.manage") },
      { to: "/teams", label: "Teams" },
      { to: "/roles", label: "Roles" },
      { to: "/webhooks", label: "Webhooks", shown: admin },
      { to: "/decision-hooks", label: "Decision hooks", shown: admin },
      {
        to: "/project-settings",
        label: "Project settings",
        shown: (session) => admin(session) || mayUnlimited(session, "flag-templates.manage"),
      },
    ],
  },
  {
    heading: "Help",
    pages: [{ to: "/docs", label: "Docs" }],
  },
  {
    heading: "Install",
    pages: [
      { to: "/plugins", label: "Plugins", shown: installAdmin },
      { to: "/projects", label: "Projects", shown: installAdmin },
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

/** Who the person is here: an install admin as one, then their role and limits in the
 * project. */
export function standing({ install_admin, role, groups, own_flags }: Session): string {
  const limited = groups === null ? "" : `, limited to ${groups.join(", ")}`;
  const here = `${role ?? "no role"}${limited}${own_flags ? ", own flags only" : ""}`;
  return install_admin ? `install admin; ${here} in this project` : here;
}
