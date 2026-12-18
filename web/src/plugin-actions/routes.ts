import { createRoute } from "@tanstack/react-router";

import { shell } from "../shell/route.tsx";
import { PluginActionsPage } from "./PluginActionsPage.tsx";

export const pluginActions = createRoute({ getParentRoute: () => shell, path: "plugin-actions", component: PluginActionsPage });
