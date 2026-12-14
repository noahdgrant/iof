import { createRoute } from "@tanstack/react-router";

import { shell } from "../shell/route.tsx";
import { PluginPage } from "./PluginPage.tsx";
import { PluginsPage } from "./PluginsPage.tsx";

export const plugins = createRoute({ getParentRoute: () => shell, path: "plugins", component: PluginsPage });
export const plugin = createRoute({ getParentRoute: () => shell, path: "plugins/$name", component: PluginPage });
