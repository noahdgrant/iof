/** What the plugin pages read: the install's, and no project's. Each route needs an
 * install admin. */
import { useQuery } from "@tanstack/react-query";

import { answered, operator } from "../api/client.ts";
import { REFRESH_MS } from "../lib/polling.ts";

const install = operator(undefined);

export const usePlugins = (enabled: boolean) =>
  useQuery({
    queryKey: ["plugins"],
    enabled,
    refetchInterval: REFRESH_MS,
    queryFn: async () => (await answered(install.GET("/v1/plugins"))).plugins,
  });

export const usePlugin = (name: string, enabled: boolean) =>
  useQuery({
    queryKey: ["plugin", name],
    enabled,
    refetchInterval: REFRESH_MS,
    queryFn: () => answered(install.GET("/v1/plugins/{name}", { params: { path: { name } } })),
  });

/** The publishers trusted now, IoF's own first. */
export const usePublishers = (enabled: boolean) =>
  useQuery({
    queryKey: ["publishers"],
    enabled,
    refetchInterval: REFRESH_MS,
    queryFn: async () => (await answered(install.GET("/v1/publishers"))).publishers,
  });
