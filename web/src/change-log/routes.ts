import { createRoute } from "@tanstack/react-router";

import { shell } from "../shell/route.tsx";
import { ChangeLogPage } from "./ChangeLogPage.tsx";

export const changeLog = createRoute({ getParentRoute: () => shell, path: "change-log", component: ChangeLogPage });
