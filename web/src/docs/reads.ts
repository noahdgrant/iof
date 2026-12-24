/** What the guide pages read: IoF's guides and release notes, which need no sign-in, and the
 * guides of the plugins the project is granted, for a person signed in (design/ui.md, "Guides"). */
import { keepPreviousData, useQuery } from "@tanstack/react-query";

import { answered, operator } from "../api/client.ts";

/** The guides and their groups, or with `search` the guides that hold each of its words. */
export const useGuides = (project: string | undefined, search: string, { enabled = true }: { enabled?: boolean } = {}) =>
  useQuery({
    queryKey: ["guides", project, search],
    enabled,
    queryFn: async () => {
      const query = search === "" ? {} : { q: search };
      return answered(operator(project).GET("/v1/guides", { params: { query } }));
    },
    placeholderData: keepPreviousData,
    // A guide is the server's, and changes only with it or with a plugin.
    refetchInterval: false,
  });

export const useGuide = (project: string | undefined, name: string) =>
  useQuery({
    queryKey: ["guide", project, name],
    queryFn: () => answered(operator(project).GET("/v1/guides/{name}", { params: { path: { name } } })),
    refetchInterval: false,
  });

export const usePluginGuide = (project: string | undefined, plugin: string) =>
  useQuery({
    queryKey: ["plugin-guide", project, plugin],
    queryFn: () => answered(operator(project).GET("/v1/plugin-guides/{plugin}", { params: { path: { plugin } } })),
    refetchInterval: false,
  });

/** IoF's releases up to the version the server runs, newest first. */
export const useReleases = (project: string | undefined) =>
  useQuery({
    queryKey: ["releases", project],
    queryFn: () => answered(operator(project).GET("/v1/release-notes")),
    refetchInterval: false,
  });

/** What one release changed, once its version is known. */
export const useReleaseNotes = (project: string | undefined, version: string | undefined) =>
  useQuery({
    queryKey: ["release-notes", project, version],
    enabled: version !== undefined,
    queryFn: () => answered(operator(project).GET("/v1/release-notes/{version}", { params: { path: { version: version! } } })),
    refetchInterval: false,
  });
