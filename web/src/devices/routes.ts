import { createRoute } from "@tanstack/react-router";

import { shell } from "../shell/route.tsx";
import { DevicePage } from "./DevicePage.tsx";
import { DevicesPage } from "./DevicesPage.tsx";

export const devices = createRoute({ getParentRoute: () => shell, path: "devices", component: DevicesPage });
export const device = createRoute({ getParentRoute: () => shell, path: "devices/$id", component: DevicePage });
