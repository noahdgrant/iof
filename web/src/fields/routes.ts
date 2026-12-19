import { createRoute } from "@tanstack/react-router";

import { shell } from "../shell/route.tsx";
import { DeviceFieldsPage } from "./DeviceFieldsPage.tsx";

export const deviceFields = createRoute({ getParentRoute: () => shell, path: "device-fields", component: DeviceFieldsPage });
