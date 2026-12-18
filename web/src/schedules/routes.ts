import { createRoute } from "@tanstack/react-router";

import { shell } from "../shell/route.tsx";
import { PresetsPage } from "./PresetsPage.tsx";
import { SchedulesPage } from "./SchedulesPage.tsx";

export const schedules = createRoute({ getParentRoute: () => shell, path: "schedules", component: SchedulesPage });
export const schedulePresets = createRoute({ getParentRoute: () => shell, path: "schedules/presets", component: PresetsPage });
