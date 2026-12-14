/** The frame of every page: the navigation rail with the project switcher, and who is
 * signed in (design/ui.md, "The look"). */
import { Link, Navigate, Outlet, useRouter, useRouterState } from "@tanstack/react-router";

import { useState } from "react";

import logoDark from "../../../docs/assets/logo-dark.svg";
import { ApiError, type Session } from "../api/client.ts";
import { PageHeading } from "../components/page-heading.tsx";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "../components/ui/dropdown-menu.tsx";
import { useSession } from "../lib/person.ts";
import { Keyboard, paletteKeys, type Open } from "./Keyboard.tsx";
import { RAIL } from "./rail.ts";
import { SettingsMenu } from "./SettingsMenu.tsx";

const DEFAULT_PROJECT = "default";

const ITEM = "block rounded-md px-2 py-1.5 no-underline";

/** The person's role and limits. */
function standing({ role, groups, own_flags }: Session): string {
  const limited = groups === null ? "" : `, limited to ${groups.join(", ")}`;
  return `${role ?? "no role"}${limited}${own_flags ? ", own flags only" : ""}`;
}

export function Shell() {
  const project = useRouterState({ select: (state) => (state.location.search as { project?: string }).project });
  const session = useSession(project);
  const built = useRouter().routesByPath;
  const [open, setOpen] = useState<Open>();

  // A session that has ended sends the person to sign in (main.tsx), which is no failure to show.
  const leaving = session.error instanceof ApiError && session.error.status === 401;
  if (session.isPending || leaving) return <p className="p-4">Loading…</p>;
  // One read again and not answered leaves what the page shows, and what is typed in it.
  if (!session.data) {
    return (
      <main className="p-4">
        <PageHeading title="Not loaded" />
        <p role="alert">{session.error?.message}</p>
      </main>
    );
  }
  const { data } = session;
  // A person with no role in the default project, who asked for no other, goes to their first.
  const first = data.projects[0];
  if (project === undefined && data.role === null && first !== undefined && first !== DEFAULT_PROJECT) {
    return <Navigate to="/flags" search={{ project: first }} replace />;
  }
  const sections = RAIL.map(({ heading, pages }) => ({ heading, pages: pages.filter((page) => page.shown?.(data) ?? true) }));
  const others = data.project !== DEFAULT_PROJECT || data.projects.some((name) => name !== DEFAULT_PROJECT);
  const named = (name: string) => (name === DEFAULT_PROJECT ? undefined : name);
  const box = "flex w-full flex-col items-start rounded-md border border-nav-line px-2 py-[5px] leading-snug";
  const current = (
    <>
      <span className="text-[11px] text-nav-heading">Project</span> <span>{data.project}</span>
    </>
  );

  return (
    <>
      <a href="#content" className="sr-only focus:not-sr-only focus:absolute focus:bg-surface focus:p-2">
        Skip to content
      </a>
      <div className="flex min-h-screen flex-col md:flex-row">
        {/* Above the page in a narrow window, so that the page need not scroll sideways. */}
        <div className="rail flex shrink-0 flex-col gap-2 bg-nav px-2.5 py-3 text-nav-ink md:w-44">
          <Link to="/flags" search={{ project }} className="px-1.5">
            {/* The logo for a dark background: the rail is dark in both themes. */}
            <img src={logoDark} alt="IoF" width={75} height={34} />
          </Link>
          <nav aria-label="Project">
            {others ? (
              <DropdownMenu>
                <DropdownMenuTrigger className={`${box} cursor-pointer hover:bg-nav-hover`}>{current}</DropdownMenuTrigger>
                <DropdownMenuContent align="start">
                  {data.projects.map((name) => (
                    <DropdownMenuItem key={name} asChild>
                      <Link
                        to="/flags"
                        search={{ project: named(name) }}
                        className="text-ink"
                        aria-current={name === data.project ? "true" : undefined}
                      >
                        {name}
                      </Link>
                    </DropdownMenuItem>
                  ))}
                </DropdownMenuContent>
              </DropdownMenu>
            ) : (
              <p className={box}>{current}</p>
            )}
          </nav>
          <button
            type="button"
            aria-keyshortcuts="Control+K Meta+K"
            onClick={() => setOpen("palette")}
            className="flex min-h-8 w-full cursor-pointer items-center justify-between gap-2 rounded-md border border-nav-line px-2 text-nav-ink-muted hover:bg-nav-hover hover:text-nav-ink"
          >
            Find
            <kbd className="font-sans text-[11px]">{paletteKeys()}</kbd>
          </button>
          <nav aria-label="Pages">
            {sections.filter(({ pages }) => pages.length > 0).map(({ heading, pages }) => (
              <div key={heading}>
                <h2 className="px-2 pt-4 pb-1 text-[15px] font-semibold text-nav-heading">{heading}</h2>
                <ul className="flex flex-col gap-0.5">
                  {pages.map((page) => (
                    <li key={page.to}>
                      {page.to in built ? (
                        <Link
                          to={page.to}
                          search={{ project }}
                          activeOptions={{ includeSearch: false }}
                          className={`${ITEM} text-nav-ink-muted hover:bg-nav-hover hover:text-nav-ink aria-[current=page]:bg-nav-current aria-[current=page]:text-nav-on-current`}
                        >
                          {page.label}
                        </Link>
                      ) : (
                        <span aria-disabled="true" title="Not built yet" className={`${ITEM} text-nav-ink-muted`}>
                          {page.label}
                        </span>
                      )}
                    </li>
                  ))}
                </ul>
              </div>
            ))}
          </nav>
          <div role="group" aria-label="Account" className="mt-auto flex flex-col items-start gap-1.5 border-t border-nav-line px-2 pt-3 text-xs text-nav-ink-muted">
            <span className="break-words">
              {data.name} ({standing(data)})
            </span>
            <SettingsMenu csrf={data.csrf} onShortcuts={() => setOpen("shortcuts")} />
          </div>
        </div>
        <main id="content" className="flex min-w-0 flex-1 flex-col gap-3 px-5 pt-[18px] pb-8">
          <Outlet />
        </main>
      </div>
      <Keyboard session={data} open={open} setOpen={setOpen} />
    </>
  );
}
