import { createRoute, createRouter, redirect } from "@tanstack/react-router";

import { parseSearch, stringifySearch } from "./lib/url.ts";
import { docsPages } from "./docs/routes.ts";
import * as pages from "./routes.ts";
import { root, shell } from "./shell/route.tsx";
import { SignInPage } from "./signin/SignInPage.tsx";

const signIn = createRoute({ getParentRoute: () => root, path: "sign-in", component: SignInPage });
const home = createRoute({
  getParentRoute: () => root,
  path: "/",
  beforeLoad: ({ search }) => {
    throw redirect({ to: "/flags", search, replace: true });
  },
});

export const router = createRouter({
  routeTree: root.addChildren([home, signIn, docsPages, shell.addChildren({ ...pages })]),
  parseSearch,
  stringifySearch,
});

declare module "@tanstack/react-router" {
  interface Register {
    router: typeof router;
  }
  interface HistoryState {
    /** The cursors of the pages before the one shown, by the list's prefix (components/list.tsx). */
    trails?: Record<string, string[]>;
  }
}
