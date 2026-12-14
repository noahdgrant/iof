import { createRoute } from "@tanstack/react-router";

import { shell } from "../shell/route.tsx";
import { FieldsPage } from "./FieldsPage.tsx";

export const fields = createRoute({ getParentRoute: () => shell, path: "fields", component: FieldsPage });
