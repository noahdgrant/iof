import { answered, operator } from "../api/client.ts";
import { may } from "../lib/person.ts";
import { FEW, type Find } from "../palette/find.ts";
import { shownRole } from "./describe.ts";

export const people: Find = {
  kind: "People",
  shown: (session) => may(session, "people.manage"),
  read: async (project, q) => {
    const { people, total } = await answered(operator(project).GET("/v1/people", { params: { query: { q, limit: FEW, sort: "name" } } }));
    const found = people.map((person) => ({
      name: person.name,
      detail: shownRole(person),
      place: { to: "/people/$id", params: { id: String(person.id) } },
    }));
    return { found, total: total ?? found.length };
  },
  list: (q) => ({ to: "/access", search: { q } }),
};

export const keys: Find = {
  kind: "Keys",
  shown: (session) => may(session, "keys.manage"),
  read: async (project, q) => {
    const { keys, total } = await answered(operator(project).GET("/v1/keys", { params: { query: { q, limit: FEW, sort: "name", revoked: "false" } } }));
    const found = keys.map((key) => ({
      name: key.name,
      detail: shownRole(key),
      place: { to: "/keys/$id", params: { id: String(key.id) } },
    }));
    return { found, total: total ?? found.length };
  },
  list: (q) => ({ to: "/access", search: { keys_q: q } }),
};
