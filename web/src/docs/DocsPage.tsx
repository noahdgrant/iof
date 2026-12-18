/** IoF's guides, as of the server's version, and the guides of the plugins the project is
 * granted: listed, searched and read (IOF-396, IOF-399). Anyone may read IoF's; a plugin's is
 * listed for a person signed in (design/ui.md, "Guides"). */
import { Link, useParams, useRouterState } from "@tanstack/react-router";
import { useDeferredValue, useEffect, useRef, useState } from "react";

import type { components } from "../api/schema";
import { Breadcrumb, PageHeader, PageHeading, SectionHeading } from "../components/page-heading.tsx";
import { field } from "../components/form.tsx";
import { useProject } from "../lib/project.ts";
import { Content } from "./Content.tsx";
import { useGuide, useGuides, usePluginGuide } from "./reads.ts";

type Listed = components["schemas"]["GuideListed"];
type Guide = components["schemas"]["Guide"];

/** Where a guide's page is. */
export const guidePath = ({ name, plugin }: Pick<Listed, "name" | "plugin">) =>
  plugin ? `/docs/plugins/${encodeURIComponent(name)}` : `/docs/${encodeURIComponent(name)}`;

function GuideLink({ guide }: { guide: Listed }) {
  const project = useProject();
  return (
    <Link to={guidePath(guide)} search={{ project }} className="font-medium">
      {guide.title}
    </Link>
  );
}

function Mark({ guide }: { guide: Listed }) {
  if (!guide.plugin) return null;
  return <span className="rounded border border-line px-1.5 text-xs text-ink-muted">Plugin {guide.plugin}</span>;
}

function Listing({ guides }: { guides: Listed[] }) {
  return (
    <ul className="flex flex-col divide-y divide-line rounded-lg border border-line bg-surface">
      {guides.map((guide) => (
        <li key={guidePath(guide)} className="flex flex-col gap-0.5 px-3 py-2">
          <span className="flex flex-wrap items-baseline gap-2">
            <GuideLink guide={guide} />
            <Mark guide={guide} />
          </span>
          <span className="text-ink-muted">{guide.summary}</span>
        </li>
      ))}
    </ul>
  );
}

/** Each guide that matched, with the lines where. */
function Found({ guides }: { guides: Listed[] }) {
  return (
    <ul className="flex flex-col gap-3">
      {guides.map((guide) => (
        <li key={guidePath(guide)} className="flex flex-col gap-1.5 rounded-lg border border-line bg-surface px-3 py-2">
          <span className="flex flex-wrap items-baseline gap-2">
            <GuideLink guide={guide} />
            <Mark guide={guide} />
          </span>
          {(guide.matches ?? []).map((excerpt) => (
            <pre key={excerpt.line} className="overflow-x-auto rounded bg-surface-muted px-2 py-1 font-mono text-xs whitespace-pre-wrap">
              {excerpt.text
                .split("\n")
                .map((line, at) => `${String(excerpt.line + at).padStart(4)}  ${line}`)
                .join("\n")}
            </pre>
          ))}
        </li>
      ))}
    </ul>
  );
}

export function DocsPage() {
  const project = useProject();
  const [typed, setTyped] = useState("");
  const search = useDeferredValue(typed.trim());
  const guides = useGuides(project, search);
  const ours = guides.data?.filter((guide) => !guide.plugin) ?? [];
  const theirs = guides.data?.filter((guide) => guide.plugin) ?? [];
  return (
    <>
      <PageHeader title="Docs">
        <input
          type="search"
          aria-label="Search the guides"
          placeholder="Search the guides"
          className={`${field} w-64`}
          value={typed}
          onChange={(event) => setTyped(event.target.value)}
        />
      </PageHeader>
      {guides.isPending && <p>Loading…</p>}
      {guides.isError && <p role="alert">{guides.error.message}</p>}
      {guides.data && search !== "" && (
        <>
          <p role="status" className="text-ink-muted">
            {guides.data.length === 0
              ? `No guide holds every one of: ${search}`
              : `${guides.data.length} ${guides.data.length === 1 ? "guide holds" : "guides hold"} every one of: ${search}`}
          </p>
          <Found guides={guides.data} />
        </>
      )}
      {guides.data && search === "" && (
        <>
          <p className="text-ink-muted">IoF's guides, as of the version this server runs.</p>
          <Listing guides={ours} />
          {theirs.length > 0 && (
            <>
              <SectionHeading>The project's plugins' guides</SectionHeading>
              <Listing guides={theirs} />
            </>
          )}
        </>
      )}
    </>
  );
}

/** A guide, at the part its link named. */
function Shown({ guide }: { guide: Guide }) {
  const hash = useRouterState({ select: (state) => state.location.hash });
  const article = useRef<HTMLElement>(null);

  useEffect(() => {
    document.title = `${guide.title} · IoF`;
  }, [guide.title]);

  useEffect(() => {
    if (hash) article.current?.querySelector(`[id="${CSS.escape(hash)}"]`)?.scrollIntoView();
  }, [hash, guide]);

  // Its first heading is the page's.
  return (
    <article ref={article} className="guide max-w-3xl">
      <Content parts={guide.content} />
    </article>
  );
}

function GuideView({ guide, failed }: { guide: Guide | undefined; failed: Error | null }) {
  const project = useProject();
  if (failed) {
    return (
      <>
        <PageHeading title="No such guide" />
        <p role="alert">{failed.message}</p>
        <p>
          <Link to="/docs" search={{ project }}>
            Docs
          </Link>
        </p>
      </>
    );
  }
  if (!guide) return <p>Loading…</p>;
  return (
    <>
      <Breadcrumb to="/docs" list="Docs" name={guide.plugin ? `Plugin ${guide.plugin}` : guide.name} project={project} />
      <Shown guide={guide} />
    </>
  );
}

export function GuidePage() {
  const { name } = useParams({ strict: false }) as { name: string };
  const guide = useGuide(useProject(), name);
  return <GuideView guide={guide.data} failed={guide.error} />;
}

export function PluginGuidePage() {
  const { plugin } = useParams({ strict: false }) as { plugin: string };
  const guide = usePluginGuide(useProject(), plugin);
  return <GuideView guide={guide.data} failed={guide.error} />;
}
