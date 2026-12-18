/** The actions of the plugins on in a project, as the server lists them, and the call that
 * runs one. Which plugin and action come from the list, so no plugin is named here. */
import { useQuery } from "@tanstack/react-query";

import { answered, operator, type Session } from "../api/client.ts";
import type { components } from "../api/schema";
import type { Call } from "../components/dialog.tsx";
import { may, mayEverywhere, mayUnlimited } from "../lib/person.ts";
import type { Placement, Schema } from "./schema.ts";

export type PluginAction = Omit<components["schemas"]["ProjectPluginAction"], "input" | "result"> & { input: Schema; result: Schema };

/** Every action of each plugin on and running in the project. Any role may read them. */
export const usePluginActions = (project: string | undefined, { enabled = true }: { enabled?: boolean } = {}) =>
  useQuery({
    queryKey: ["plugin-actions", project],
    enabled,
    refetchInterval: false,
    queryFn: async () => (await answered(operator(project).GET("/v1/plugin-actions"))).actions as PluginAction[],
  });

/** Runs the action with `body`. */
export const run = (project: string | undefined, csrf: string, { plugin, name }: Pick<PluginAction, "plugin" | "name">, body: Record<string, unknown>) =>
  operator(project).POST("/v1/plugins/{name}/actions/{action}", {
    params: { path: { name: plugin, action: name } },
    headers: { "X-IoF-CSRF": csrf },
    body: body as Record<string, never>,
  }) as ReturnType<Call<unknown>>;

/** Whether the person's role allows what the action needs. The server checks the flag and
 * group of each call again. */
export function allowed(session: Session, { needs }: Pick<PluginAction, "needs">) {
  switch (needs) {
    case "reading":
      return may(session, "devices.read");
    case "setting_a_flag":
      return may(session, "flags.set") || mayEverywhere(session, "flags.set-all");
    case "managing_groups":
      return mayUnlimited(session, "groups.manage");
  }
}

/** The actions offered at `placement` that the person may run, by plugin in the server's order. */
export function offered(actions: PluginAction[], placement: Placement, session: Session): [string, PluginAction[]][] {
  const by = new Map<string, PluginAction[]>();
  for (const action of actions) {
    if (action.applies_to !== placement || !allowed(session, action)) continue;
    by.set(action.plugin, [...(by.get(action.plugin) ?? []), action]);
  }
  return [...by];
}
