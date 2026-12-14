/** What several areas read whole. The key of each is here with its query, and holds what the
 * API answered as it answered it, so that no page finds another's shape under the same key.
 * A refusal is the query's error, for the page to show. */
import { useQuery } from "@tanstack/react-query";

import { answered, operator } from "../api/client.ts";

type Project = string | undefined;

interface Options {
  /** Whether to read at all, where the server would refuse some people. */
  enabled?: boolean;
  /** How often to read it again, for a page that shows it. */
  refetchInterval?: number;
}

/** The project's teams. The server refuses a person with no role. */
export const useTeams = (project: Project, { enabled, refetchInterval }: Options = {}) =>
  useQuery({ queryKey: ["teams", project], enabled, refetchInterval, queryFn: () => answered(operator(project).GET("/v1/teams")) });

/** The project's roles, the built-in ones first. The server refuses a person with no role. */
export const useRoles = (project: Project, { enabled, refetchInterval }: Options = {}) =>
  useQuery({ queryKey: ["roles", project], enabled, refetchInterval, queryFn: () => answered(operator(project).GET("/v1/roles")) });

/** The fields defined in the project. The server refuses a person limited to groups. */
export const useFields = (project: Project, { enabled }: Options = {}) =>
  useQuery({ queryKey: ["fields", project], enabled, queryFn: () => answered(operator(project).GET("/v1/fields")) });

/** Every group the person may see, with its devices. The server refuses a person who may not
 * read devices. */
export const useGroups = (project: Project, { enabled }: Options = {}) =>
  useQuery({ queryKey: ["groups", project], enabled, queryFn: () => answered(operator(project).GET("/v1/groups")) });
