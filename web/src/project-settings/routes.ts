import { createRoute } from "@tanstack/react-router";

import { shell } from "../shell/route.tsx";
import { ProjectSettingsPage } from "./ProjectSettingsPage.tsx";

export const projectSettings = createRoute({ getParentRoute: () => shell, path: "project-settings", component: ProjectSettingsPage });
