import { Link } from "@tanstack/react-router";
import { useEffect, useRef, type ReactNode } from "react";

import { LEADS_BACK } from "../lib/moving.ts";

/** Whether a page has been shown since the application loaded. */
let shown = false;

/** A page's heading, which is also what its title says (WCAG 2.4.2). */
export function PageHeading({ title }: { title: string }) {
  const heading = useRef<HTMLHeadingElement>(null);
  useEffect(() => {
    document.title = `${title} · IoF`;
    // The link or row that led here went with its page, so the focus would be nowhere. The
    // page keeps its place: going back to a list returns to where the person was in it.
    if (shown && document.activeElement === document.body) heading.current?.focus({ preventScroll: true });
    shown = true;
  }, [title]);
  // It also takes the focus where a change removed what had it (components/dialog.tsx).
  return (
    <h1 ref={heading} tabIndex={-1} className="min-w-0 break-words">
      {title}
    </h1>
  );
}

/** The top of a list's page: its heading, with what the page does at the other side. */
export function PageHeader({ title, children }: { title: string; children?: ReactNode }) {
  return (
    <div className="flex min-h-8 flex-wrap items-center gap-2.5">
      <div className="mr-auto">
        <PageHeading title={title} />
      </div>
      {children}
    </div>
  );
}

/** The heading of a part of a page. */
export const SectionHeading = ({ children }: { children: ReactNode }) => <h2 className="mt-2.5 text-[15px] font-semibold">{children}</h2>;

/** The way back from the page of one thing to the list it is in. */
export function Breadcrumb({ to, list, name, project }: { to: string; list: string; name: string; project: string | undefined }) {
  return (
    <nav aria-label="Breadcrumb" className="flex items-baseline gap-1.5 font-mono text-xs">
      <Link {...LEADS_BACK} to={to} search={{ project }} className="font-sans no-underline hover:underline">
        {list}
      </Link>
      <span className="min-w-0 break-all text-ink-muted">/ {name}</span>
    </nav>
  );
}
