import { createRoute } from "@tanstack/react-router";

import { shell } from "../shell/route.tsx";
import { StalePage } from "./StalePage.tsx";

export const stale = createRoute({ getParentRoute: () => shell, path: "stale", component: StalePage });
