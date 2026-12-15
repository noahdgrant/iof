import { createRoute } from "@tanstack/react-router";

import { shell } from "../shell/route.tsx";
import { TemplatesPage } from "./TemplatesPage.tsx";

export const flagTemplates = createRoute({ getParentRoute: () => shell, path: "flag-templates", component: TemplatesPage });
