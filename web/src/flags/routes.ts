import { createRoute } from "@tanstack/react-router";

import { shell } from "../shell/route.tsx";
import { FlagPage } from "./FlagPage.tsx";
import { FlagsPage } from "./FlagsPage.tsx";

export const flags = createRoute({ getParentRoute: () => shell, path: "flags", component: FlagsPage });
export const flag = createRoute({ getParentRoute: () => shell, path: "flags/$name", component: FlagPage });
