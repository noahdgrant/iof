import { answered, operator } from "../api/client.ts";
import { may } from "../lib/person.ts";
import { FEW, type Find } from "../palette/find.ts";
import { health } from "./describe.ts";

export const devices: Find = {
  kind: "Devices",
  shown: (session) => may(session, "devices.read"),
  read: async (project, q) => {
    const { devices, total } = await answered(operator(project).GET("/v1/devices", { params: { query: { q, limit: FEW } } }));
    const found = devices.map((device) => ({
      name: device.id,
      detail: health(device).words,
      place: { to: "/devices/$id", params: { id: device.id } },
    }));
    return { found, total: total ?? found.length };
  },
  list: (q) => ({ to: "/devices", search: { q } }),
};
