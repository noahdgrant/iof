import { answered, operator } from "../api/client.ts";
import { FEW, type Find } from "../palette/find.ts";
import { status } from "./describe.ts";
import { CLOSED, lifecycleOf } from "./lifecycle.ts";

export const flags: Find = {
  kind: "Flags",
  shown: ({ role, install_admin }) => role !== null || install_admin,
  read: async (project, q) => {
    const { flags, total } = await answered(operator(project).GET("/v1/flags", { params: { query: { q, limit: FEW } } }));
    const found = flags.map((flag) => {
      const lifecycle = lifecycleOf(flag.state);
      const detail = lifecycle === "active" ? status(flag) : CLOSED[lifecycle];
      return { name: flag.name, detail, place: { to: "/flags/$name", params: { name: flag.name } } };
    });
    return { found, total: total ?? found.length };
  },
  list: (q) => ({ to: "/flags", search: { show: "all", q } }),
};
