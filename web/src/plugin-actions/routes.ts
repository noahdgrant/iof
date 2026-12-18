import { createRoute } from "@tanstack/react-router";

import { shell } from "../shell/route.tsx";
import { PluginPlacePage } from "./PluginPlacePage.tsx";

export const pluginPlace = createRoute({ getParentRoute: () => shell, path: "p/$plugin", component: PluginPlacePage });
