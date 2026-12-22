import { answered, operator } from "../api/client.ts";
import { admin } from "../lib/person.ts";
import { holds } from "../palette/match.ts";
import { FEW, type Find } from "../palette/find.ts";
import { RULES } from "./dialogs.tsx";

export const decisionHooks: Find = {
  kind: "Decision hooks",
  shown: (session) => admin(session),
  // The API lists decision hooks whole, so the few that fit are chosen here.
  read: async (project, typed) => {
    const fit = (await answered(operator(project).GET("/v1/decision-hooks"))).hooks.filter(({ url }) => holds(typed, url));
    const found = fit.slice(0, FEW).map(({ id, url, on_no_answer }) => ({
      name: url,
      detail: RULES[on_no_answer],
      place: { to: "/decision-hooks/$id", params: { id: String(id) } },
    }));
    return { found, total: fit.length };
  },
  list: () => ({ to: "/decision-hooks" }),
};
