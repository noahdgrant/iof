/** What several areas read whole. The key of each is here with its query, and holds what the
 * API answered as it answered it, so that no page finds another's shape under the same key.
 * A refusal is the query's error, for the page to show. */
import { keepPreviousData, useQuery } from "@tanstack/react-query";

import { answered, operator } from "../api/client.ts";

type Project = string | undefined;

interface Options {
  /** Whether to read at all, where the server would refuse some people. */
  enabled?: boolean;
}

/** The project's teams. The server refuses a person with no role. */
export const useTeams = (project: Project, { enabled }: Options = {}) =>
  useQuery({ queryKey: ["teams", project], enabled, queryFn: () => answered(operator(project).GET("/v1/teams")) });

/** The project's roles, the built-in ones first. The server refuses a person with no role. */
export const useRoles = (project: Project, { enabled }: Options = {}) =>
  useQuery({ queryKey: ["roles", project], enabled, queryFn: () => answered(operator(project).GET("/v1/roles")) });

/** The fields defined in the project. The server refuses a person limited to groups. */
export const useFields = (project: Project, { enabled }: Options = {}) =>
  useQuery({ queryKey: ["fields", project], enabled, queryFn: () => answered(operator(project).GET("/v1/fields")) });

/** The project's flag templates. Any role may read them. */
export const useTemplates = (project: Project, { enabled }: Options = {}) =>
  useQuery({ queryKey: ["flag-templates", project], enabled, queryFn: () => answered(operator(project).GET("/v1/flag-templates")) });

/** The project itself: its name, when it was made and its signer. Any role may read it. */
export const useProjectDetail = (project: Project) =>
  useQuery({ queryKey: ["project", project], queryFn: () => answered(operator(project).GET("/v1/project")) });

/** Whether the project requires every new flag to come from a template. Any role may read it. */
export const useTemplateRequirement = (project: Project, { enabled }: Options = {}) =>
  useQuery({
    queryKey: ["flag-template-requirement", project],
    enabled,
    queryFn: () => answered(operator(project).GET("/v1/flag-template-requirement")),
  });

/** Every group the person may see, with its devices. The server refuses a person who may not
 * read devices. */
export const useGroups = (project: Project, { enabled }: Options = {}) =>
  useQuery({ queryKey: ["groups", project], enabled, queryFn: () => answered(operator(project).GET("/v1/groups")) });

/** How many of what is searched for a box suggests. */
const SUGGESTED = 20;

/** The first groups whose name or devices hold what is typed, to suggest. The server refuses
 * a person who may not read devices. */
export const useGroupSearch = (project: Project, typed: string, { enabled }: Options = {}) =>
  useQuery({
    queryKey: ["groups", project, "suggest", typed],
    enabled,
    refetchInterval: false,
    placeholderData: keepPreviousData,
    queryFn: () => answered(operator(project).GET("/v1/groups", { params: { query: { q: typed || undefined, limit: SUGGESTED } } })),
  });

/** The first devices whose ID holds what is typed, to suggest. The server refuses a person
 * who may not read devices. */
export const useDeviceSearch = (project: Project, typed: string, { enabled }: Options = {}) =>
  useQuery({
    queryKey: ["devices", project, "suggest", typed],
    enabled,
    refetchInterval: false,
    placeholderData: keepPreviousData,
    queryFn: () => answered(operator(project).GET("/v1/devices", { params: { query: { q: typed || undefined, limit: SUGGESTED } } })),
  });
