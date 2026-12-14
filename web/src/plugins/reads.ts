/** What the plugin pages read: the install's, and no project's. Each route needs an
 * install admin. */
import { useQuery } from "@tanstack/react-query";

import { answered, operator } from "../api/client.ts";

const install = operator(undefined);

export const usePlugins = (enabled: boolean) =>
  useQuery({
    queryKey: ["plugins"],
    enabled,
    queryFn: async () => (await answered(install.GET("/v1/plugins"))).plugins,
  });

export const usePlugin = (name: string, enabled: boolean) =>
  useQuery({
    queryKey: ["plugin", name],
    enabled,
    queryFn: () => answered(install.GET("/v1/plugins/{name}", { params: { path: { name } } })),
  });

/** The publishers trusted now, IoF's own first. */
export const usePublishers = (enabled: boolean) =>
  useQuery({
    queryKey: ["publishers"],
    enabled,
    queryFn: async () => (await answered(install.GET("/v1/publishers"))).publishers,
  });
