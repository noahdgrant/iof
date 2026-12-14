import { createRoute } from "@tanstack/react-router";

import { shell } from "../shell/route.tsx";
import { SchedulesPage } from "./SchedulesPage.tsx";

export const schedules = createRoute({ getParentRoute: () => shell, path: "schedules", component: SchedulesPage });
