import { useQuery } from "@tanstack/react-query";

import { answered, operator } from "../api/client.ts";

/** The key with this ID, revoked or live, or null where the project has none. */
export const useKey = (project: string | undefined, id: number, enabled: boolean) =>
  useQuery({
    queryKey: ["keys", "one", project, id],
    enabled,
    queryFn: async () => (await answered(operator(project).GET("/v1/keys", { params: { query: { id } } }))).keys[0] ?? null,
  });

/** The person with this ID, or null where the project has none. */
export const usePerson = (project: string | undefined, id: number, enabled: boolean) =>
  useQuery({
    queryKey: ["people", "one", project, id],
    enabled,
    queryFn: async () => (await answered(operator(project).GET("/v1/people", { params: { query: { id } } }))).people[0] ?? null,
  });
