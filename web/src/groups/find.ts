import { answered, operator } from "../api/client.ts";
import { count, devicesWord } from "../lib/count.ts";
import { may } from "../lib/person.ts";
import { FEW, type Find } from "../palette/find.ts";

export const groups: Find = {
  kind: "Groups",
  shown: (session) => may(session, "devices.read"),
  read: async (project, q) => {
    const { groups, total } = await answered(operator(project).GET("/v1/groups", { params: { query: { q, limit: FEW } } }));
    const found = groups.map(({ name, devices }) => ({
      name,
      detail: `${count(devices.length)} ${devicesWord(devices.length)}`,
      place: { to: "/groups/$name", params: { name } },
    }));
    return { found, total: total ?? found.length };
  },
  list: (q) => ({ to: "/groups", search: { q } }),
};
