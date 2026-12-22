import { createRoute } from "@tanstack/react-router";

import { shell } from "../shell/route.tsx";
import { AccessPage } from "./AccessPage.tsx";
import { KeyPage } from "./KeyPage.tsx";
import { PersonPage } from "./PersonPage.tsx";

export const access = createRoute({ getParentRoute: () => shell, path: "access", component: AccessPage });
export const person = createRoute({ getParentRoute: () => shell, path: "people/$id", component: PersonPage });
export const key = createRoute({ getParentRoute: () => shell, path: "keys/$id", component: KeyPage });
