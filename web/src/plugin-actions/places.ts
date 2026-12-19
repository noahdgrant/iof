/** Each plugin's place in a project: the page of its project-wide actions, under Release in the
 * rail, named by the title of its guide or else by its name. A plugin whose own pages offer its
 * actions has none, and is named as the rail names those pages. */
import type { Session } from "../api/client.ts";
import type { components } from "../api/schema";
import { useGuides } from "../docs/reads.ts";
import { RAIL, type RailPage } from "../shell/rail.ts";
import { offered, usePluginActions, type PluginAction } from "./actions.ts";
import { WITH_PAGES_OF_ITS_OWN } from "./own-pages.ts";

type Guide = Pick<components["schemas"]["GuideListed"], "title" | "summary" | "plugin">;

export interface Place {
  plugin: string;
  title: string;
  /** What its guide is about, in one line. */
  summary: string;
  /** Whether it has a guide to link to. */
  guided: boolean;
}

/** What the page of `plugin` holds for the person: its actions, or why it holds none. */
export type Here =
  | (Place & { is: "here"; actions: PluginAction[] })
  | { is: "off" | "own-pages" | "nothing"; title: string };

/** The label of the rail's page of a plugin with pages of its own. */
const ownLabel = (plugin: string) => {
  const to = WITH_PAGES_OF_ITS_OWN[plugin];
  return RAIL.flatMap(({ pages }) => pages).find((page) => to !== undefined && page.to === to)?.label;
};

function named(guides: Guide[], plugin: string): Place {
  const guide = guides.find((each) => each.plugin === plugin);
  return { plugin, title: guide?.title ?? ownLabel(plugin) ?? plugin, summary: guide?.summary ?? "", guided: guide !== undefined };
}

/** The places of the plugins on in the project that offer the person project-wide actions, in
 * the server's order. */
export const placesOf = (actions: PluginAction[], guides: Guide[], session: Session): Place[] =>
  offered(actions, "project", session)
    .filter(([plugin]) => !(plugin in WITH_PAGES_OF_ITS_OWN))
    .map(([plugin]) => named(guides, plugin));

export function placeOf(actions: PluginAction[], guides: Guide[], session: Session, plugin: string): Here {
  const { title } = named(guides, plugin);
  if (!actions.some((action) => action.plugin === plugin)) return { is: "off", title };
  if (plugin in WITH_PAGES_OF_ITS_OWN) return { is: "own-pages", title };
  const mine = offered(actions, "project", session).find(([each]) => each === plugin)?.[1];
  return mine === undefined ? { is: "nothing", title } : { is: "here", ...named(guides, plugin), actions: mine };
}

/** The actions and guides a place is made from, read once. The guides, which name the places,
 * are read only where there is one to name, or for the page of `plugin`, which names it even
 * when it is off. A guide that can't be read leaves the plugin named by its name. */
export function usePlaceReads(project: string | undefined, session: Session | undefined, plugin?: string) {
  const actions = usePluginActions(project, { enabled: session !== undefined && session.level !== null });
  const named =
    plugin !== undefined || (session !== undefined && actions.data !== undefined && placesOf(actions.data, [], session).length > 0);
  const guides = useGuides(project, "", { enabled: named });
  const settled = !named || guides.isSuccess || guides.isError;
  return { actions, guides: guides.data?.guides ?? [], settled };
}

/** The rail's entry for each plugin's place, once what names them is read. */
export function usePlaceEntries(project: string | undefined, session: Session | undefined): RailPage[] {
  const { actions, guides, settled } = usePlaceReads(project, session);
  if (!session || !actions.data || !settled) return [];
  return placesOf(actions.data, guides, session).map(({ plugin, title }) => ({ to: "/p/$plugin", params: { plugin }, label: title }));
}
