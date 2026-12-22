import { createRoute } from "@tanstack/react-router";

import { shell } from "../shell/route.tsx";
import { TeamPage } from "./TeamPage.tsx";
import { TeamsPage } from "./TeamsPage.tsx";

export const teams = createRoute({ getParentRoute: () => shell, path: "teams", component: TeamsPage });
export const team = createRoute({ getParentRoute: () => shell, path: "teams/$id", component: TeamPage });
