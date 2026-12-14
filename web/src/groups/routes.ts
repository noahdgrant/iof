import { createRoute } from "@tanstack/react-router";

import { shell } from "../shell/route.tsx";
import { GroupPage } from "./GroupPage.tsx";
import { GroupsPage } from "./GroupsPage.tsx";

export const groups = createRoute({ getParentRoute: () => shell, path: "groups", component: GroupsPage });
export const group = createRoute({ getParentRoute: () => shell, path: "groups/$name", component: GroupPage });
