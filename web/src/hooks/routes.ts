import { createRoute } from "@tanstack/react-router";

import { shell } from "../shell/route.tsx";
import { DecisionHookPage } from "./DecisionHookPage.tsx";
import { DecisionHooksPage } from "./DecisionHooksPage.tsx";

export const decisionHooks = createRoute({ getParentRoute: () => shell, path: "decision-hooks", component: DecisionHooksPage });
export const decisionHook = createRoute({ getParentRoute: () => shell, path: "decision-hooks/$id", component: DecisionHookPage });
