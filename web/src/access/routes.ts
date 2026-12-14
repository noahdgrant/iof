import { createRoute } from "@tanstack/react-router";

import { shell } from "../shell/route.tsx";
import { AccessPage } from "./AccessPage.tsx";

export const access = createRoute({ getParentRoute: () => shell, path: "access", component: AccessPage });
