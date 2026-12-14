import { useRouterState } from "@tanstack/react-router";

/** The project the URL names, or nothing for the default one. */
export const useProject = () =>
  useRouterState({ select: (state) => (state.location.search as { project?: string }).project || undefined });
