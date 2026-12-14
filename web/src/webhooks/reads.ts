import { useQuery } from "@tanstack/react-query";

import { answered, operator } from "../api/client.ts";
import { REFRESH_MS } from "../lib/polling.ts";

/** The project's webhooks. The API has no route for one of them, and lists them whole. */
export const useWebhooks = (project: string | undefined, enabled: boolean) =>
  useQuery({
    queryKey: ["webhooks", project],
    enabled,
    refetchInterval: REFRESH_MS,
    queryFn: () => answered(operator(project).GET("/v1/webhooks")),
  });

/** A webhook's latest deliveries, newest first. */
export const useDeliveries = (project: string | undefined, id: number, enabled: boolean) =>
  useQuery({
    queryKey: ["deliveries", project, id],
    enabled,
    refetchInterval: REFRESH_MS,
    queryFn: () => answered(operator(project).GET("/v1/webhooks/{id}/deliveries", { params: { path: { id } } })),
  });
