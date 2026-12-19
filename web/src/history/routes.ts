import { createRoute } from "@tanstack/react-router";

import { shell } from "../shell/route.tsx";
import { HistoryPage } from "./HistoryPage.tsx";

export const history = createRoute({ getParentRoute: () => shell, path: "history", component: HistoryPage });
