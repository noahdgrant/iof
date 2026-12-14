import { createRoute } from "@tanstack/react-router";

import { shell } from "../shell/route.tsx";
import { ProjectsPage } from "./ProjectsPage.tsx";

export const projects = createRoute({ getParentRoute: () => shell, path: "projects", component: ProjectsPage });
