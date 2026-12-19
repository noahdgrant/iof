import { createRoute } from "@tanstack/react-router";

import { shell } from "../shell/route.tsx";
import { ScheduleTemplatesPage } from "./ScheduleTemplatesPage.tsx";
import { SchedulesPage } from "./SchedulesPage.tsx";

export const schedules = createRoute({ getParentRoute: () => shell, path: "schedules", component: SchedulesPage });
export const scheduleTemplates = createRoute({ getParentRoute: () => shell, path: "schedules/templates", component: ScheduleTemplatesPage });
