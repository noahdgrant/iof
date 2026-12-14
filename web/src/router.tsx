import { createRootRoute, createRoute, createRouter, redirect } from "@tanstack/react-router";

import { PageHeading } from "./components/page-heading.tsx";
import { FlagPage } from "./flags/FlagPage.tsx";
import { FlagsPage } from "./flags/FlagsPage.tsx";
import { parseSearch, stringifySearch } from "./lib/url.ts";
import { Shell } from "./shell/Shell.tsx";
import { SignInPage } from "./signin/SignInPage.tsx";

const root = createRootRoute({
  notFoundComponent: () => (
    <main className="p-4">
      <PageHeading title="No such page" />
      <p>
        <a href="/flags">Flags</a>
      </p>
    </main>
  ),
});
const signIn = createRoute({ getParentRoute: () => root, path: "sign-in", component: SignInPage });
const shell = createRoute({ getParentRoute: () => root, id: "shell", component: Shell });
const home = createRoute({
  getParentRoute: () => root,
  path: "/",
  beforeLoad: ({ search }) => {
    throw redirect({ to: "/flags", search, replace: true });
  },
});
const flags = createRoute({ getParentRoute: () => shell, path: "flags", component: FlagsPage });
const flag = createRoute({ getParentRoute: () => shell, path: "flags/$name", component: FlagPage });

export const router = createRouter({
  routeTree: root.addChildren([home, signIn, shell.addChildren([flags, flag])]),
  parseSearch,
  stringifySearch,
});

declare module "@tanstack/react-router" {
  interface Register {
    router: typeof router;
  }
  interface HistoryState {
    trail?: string[];
  }
}
