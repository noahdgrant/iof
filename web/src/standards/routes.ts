import { createRoute } from "@tanstack/react-router";

import { shell } from "../shell/route.tsx";
import { StandardsPage } from "./StandardsPage.tsx";

export const standards = createRoute({ getParentRoute: () => shell, path: "standards", component: StandardsPage });
