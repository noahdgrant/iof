import { createRoute } from "@tanstack/react-router";

import { shell } from "../shell/route.tsx";
import { RolesPage } from "./RolesPage.tsx";

export const roles = createRoute({ getParentRoute: () => shell, path: "roles", component: RolesPage });
