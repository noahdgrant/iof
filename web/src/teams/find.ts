import { answered, operator } from "../api/client.ts";
import { holds } from "../palette/match.ts";
import { FEW, type Find } from "../palette/find.ts";

export const teams: Find = {
  kind: "Teams",
  shown: ({ role }) => role !== null,
  // The API lists teams whole, so the few that fit are chosen here.
  read: async (project, typed) => {
    const fit = (await answered(operator(project).GET("/v1/teams"))).teams.filter(({ name }) => holds(typed, name));
    const found = fit.slice(0, FEW).map(({ id, name, members }) => ({
      name,
      detail: `${members.length} ${members.length === 1 ? "member" : "members"}`,
      place: { to: "/teams/$id", params: { id: String(id) } },
    }));
    return { found, total: fit.length };
  },
  list: () => ({ to: "/teams" }),
};
