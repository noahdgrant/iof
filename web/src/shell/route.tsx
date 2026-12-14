/** The route of the frame. An area's routes name it as their parent. */
import { createRootRoute, createRoute } from "@tanstack/react-router";

import { PageHeading } from "../components/page-heading.tsx";
import { Shell } from "./Shell.tsx";

export const root = createRootRoute({
  notFoundComponent: () => (
    <main className="p-4">
      <PageHeading title="No such page" />
      <p>
        <a href="/flags">Flags</a>
      </p>
    </main>
  ),
});

export const shell = createRoute({ getParentRoute: () => root, id: "shell", component: Shell });
