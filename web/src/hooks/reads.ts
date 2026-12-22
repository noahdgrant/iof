import { useQuery } from "@tanstack/react-query";

import { answered, operator } from "../api/client.ts";

/** The project's decision hooks. The API has no route for one of them, and lists them whole. */
export const useDecisionHooks = (project: string | undefined, enabled: boolean) =>
  useQuery({
    queryKey: ["decision-hooks", project],
    enabled,
    queryFn: () => answered(operator(project).GET("/v1/decision-hooks")),
  });
