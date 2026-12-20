/** IoF's guides, as of the server's version, and the guides of the plugins the project is
 * granted: listed, searched and read, a long guide with its contents beside it (IOF-396,
 * IOF-399). Anyone may read IoF's; a plugin's is
 * listed for a person signed in (design/ui.md, "Guides"). */
import { Link, useParams, useRouterState } from "@tanstack/react-router";
import { type ReactNode, useDeferredValue, useEffect, useMemo, useRef, useState } from "react";

import type { components } from "../api/schema";
import { Breadcrumb, PageHeader, PageHeading, SectionHeading } from "../components/page-heading.tsx";
import { field } from "../components/form.tsx";
import { cn } from "../lib/cn.ts";
import { useProject } from "../lib/project.ts";
import { Content } from "./Content.tsx";
import { goals, Group, type GuideGroup, headingId, kind, split } from "./groups.tsx";
import { contents, type Entry, reading, showsContents } from "./parts.ts";
import { useGuide, useGuides, usePluginGuide } from "./reads.ts";

type Listed = components["schemas"]["GuideListed"];
type Guide = components["schemas"]["Guide"];

/** Where a guide's page is. */
export const guidePath = ({ name, plugin }: Pick<Listed, "name" | "plugin">) =>
  plugin ? `/docs/plugins/${encodeURIComponent(name)}` : `/docs/${encodeURIComponent(name)}`;

function GuideLink({ guide, className = "font-medium", label }: { guide: Listed; className?: string; label?: string }) {
  const project = useProject();
  return (
    <Link to={guidePath(guide)} search={{ project }} className={className} title={label ? guide.title : undefined}>
      {label ?? guide.title}
    </Link>
  );
}

function Mark({ children }: { children: ReactNode }) {
  return <span className="rounded border border-line px-1.5 text-xs whitespace-nowrap text-ink-muted">{children}</span>;
}

/** Whose a guide is: a plugin's, or one of IoF's groups. */
function Whose({ guide, group = false }: { guide: Listed; group?: boolean }) {
  if (guide.plugin) return <Mark>Plugin {guide.plugin}</Mark>;
  if (group && guide.group) return <Mark>{guide.group}</Mark>;
  return null;
}

/** A line of text with its code, written between backticks, as code. */
function Inline({ text }: { text: string }) {
  return (
    <>
      {text.split("`").map((part, at) =>
        at % 2 === 1 ? (
          <code key={at} className="rounded-sm bg-surface-muted px-[.2em] font-mono text-xs">
            {part}
          </code>
        ) : (
          part
        ),
      )}
    </>
  );
}

/** One guide in a list: its title and, on one line, what it is about. */
function Item({ guide, className }: { guide: Listed; className?: string }) {
  return (
    <li className={cn("-mb-px flex min-w-0 flex-col gap-0.5 border-b border-line px-3.5 py-2", className)}>
      <span className="flex flex-wrap items-baseline gap-2">
        <GuideLink guide={guide} />
        <Whose guide={guide} />
      </span>
      <p className="truncate text-ink-muted" title={guide.summary.replaceAll("`", "")}>
        <Inline text={guide.summary} />
      </p>
    </li>
  );
}

function Listing({ guides, label }: { guides: Listed[]; label: string }) {
  return (
    <ul aria-label={label} className="overflow-hidden rounded-lg border border-line bg-surface">
      {guides.map((guide) => (
        <Item key={guidePath(guide)} guide={guide} />
      ))}
    </ul>
  );
}

/** A group's guides as one card: the guide to read first, marked, then the others in two
 * columns on a wide window. */
function Started({ start, rest, label }: { start: Listed | undefined; rest: Listed[]; label: string }) {
  return (
    <ul aria-label={label} className="grid grid-cols-1 overflow-hidden rounded-lg border border-line bg-surface min-[900px]:grid-cols-2">
      {start && (
        <li className="-mb-px flex flex-col gap-1 border-b border-line px-3.5 py-3 min-[900px]:col-span-2">
          <span className="self-start rounded bg-primary/10 px-1.5 text-[11px] font-semibold text-primary">Start here</span>
          <GuideLink guide={start} className="text-[14.5px] font-semibold" />
          <p className="text-ink-muted">
            <Inline text={start.summary} />
          </p>
        </li>
      )}
      {rest.map((guide, at) => (
        <Item key={guidePath(guide)} guide={guide} className={at % 2 === 0 ? "min-[900px]:border-r" : undefined} />
      ))}
    </ul>
  );
}

/** Where a newcomer begins: a card for each group with a goal, the whole card a link to the
 * group's start guide, then the way to the migrations. */
function Goals({ guides, groups }: { guides: Listed[]; groups: GuideGroup[] }) {
  const migrate = groups.find((group) => kind(group.name) === "tools");
  return (
    <section aria-labelledby="where-to-start" className="mt-2 flex flex-col gap-2">
      <h2 id="where-to-start" className="text-[15px] font-semibold">
        Where do you want to start?
      </h2>
      <ul aria-label="Places to start" className="grid grid-cols-[repeat(auto-fit,minmax(150px,1fr))] gap-2.5">
        {goals(groups, guides).map(({ group, goal, start }) => (
          <li
            key={group.name}
            className="relative flex flex-col gap-1 rounded-lg border border-line bg-surface px-3.5 py-3 hover:border-primary"
          >
            <span className="text-[14.5px] font-semibold">{group.name}</span>
            <span className="text-ink-muted">{goal}</span>
            <span className="mt-auto pt-1.5">
              <GuideLink guide={start} className="font-medium no-underline after:absolute after:inset-0" />
              <span aria-hidden="true" className="text-primary">
                {" "}
                →
              </span>
            </span>
          </li>
        ))}
      </ul>
      {migrate && (
        <p className="text-ink-muted">
          Coming from another flag tool? <a href={`#${headingId(migrate.name)}`}>
            Migrate your flags<span aria-hidden="true"> →</span>
          </a>
        </p>
      )}
    </section>
  );
}

/** The tool a migration guide leaves, from its title: "Migrate from Unleash" is Unleash. */
function tool(guide: Listed) {
  const left = guide.title.replace(/^Migrate from /, "");
  return left.startsWith("your ") ? left[0]!.toUpperCase() + left.slice(1) : left;
}

/** The migration guides, one card of links to them by the tool each leaves. */
function Migrations({ guides, label }: { guides: Listed[]; label: string }) {
  const project = useProject();
  return (
    <div className="flex flex-col gap-2.5 rounded-lg border border-line bg-surface px-3.5 py-3">
      <p>
        Each converter reads another tool's flags and writes an{" "}
        <Link to="/docs/$name" params={{ name: "import" }} search={{ project }}>
          import file
        </Link>
        ; it changes nothing in either. Pick the tool you leave:
      </p>
      <ul aria-label={label} className="grid grid-cols-[repeat(auto-fill,minmax(190px,1fr))] gap-x-4 gap-y-1">
        {guides.map((guide) => (
          <li key={guide.name}>
            <GuideLink guide={guide} className="inline-block py-0.5 font-medium" label={tool(guide)} />
          </li>
        ))}
      </ul>
      <p className="border-t border-line pt-2 text-ink-muted">Each tool's guide says what its converter reads and what it leaves out.</p>
    </div>
  );
}

/** IoF's guides group by group, each shown as the kind of card its name calls for. */
function Grouped({ guides, groups }: { guides: Listed[]; groups: GuideGroup[] }) {
  return (
    <>
      {groups.map((group) => {
        const { start, rest } = split(group, guides);
        const label = `${group.name} guides`;
        return (
          <Group key={group.name} group={group}>
            {kind(group.name) === "tools" ? (
              <Migrations guides={rest} label={label} />
            ) : (
              <Started start={start} rest={rest} label={label} />
            )}
          </Group>
        );
      })}
    </>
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
            <Whose guide={guide} group />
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
  const listed = useGuides(project, search);
  const guides = listed.data?.guides;
  const ours = guides?.filter((guide) => !guide.plugin) ?? [];
  const theirs = guides?.filter((guide) => guide.plugin) ?? [];
  const grouped = listed.data !== undefined && search === "";
  const hash = useRouterState({ select: (state) => state.location.hash });
  // A link to a group, such as the one to the migrations, is followed once the groups are shown,
  // and once only, so clearing a search later leaves the page where it is.
  const followed = useRef<string>(undefined);
  useEffect(() => {
    if (!grouped || !hash || followed.current === hash) return;
    followed.current = hash;
    document.getElementById(hash)?.scrollIntoView();
  }, [grouped, hash]);
  return (
    <>
      <PageHeader title="Docs">
        <input
          type="search"
          aria-label="Search the guides"
          placeholder="Search the guides"
          className={cn(field, "mt-0 md:w-64")}
          value={typed}
          onChange={(event) => setTyped(event.target.value)}
        />
      </PageHeader>
      {listed.isPending && <p>Loading…</p>}
      {listed.isError && <p role="alert">{listed.error.message}</p>}
      {guides && search !== "" && (
        <>
          <p role="status" className="text-ink-muted">
            {guides.length === 0
              ? `No guide holds every one of: ${search}`
              : `${guides.length} ${guides.length === 1 ? "guide holds" : "guides hold"} every one of: ${search}`}
          </p>
          <Found guides={guides} />
        </>
      )}
      {grouped && (
        <>
          <p className="text-ink-muted">IoF's guides, as of the version this server runs.</p>
          <Goals guides={ours} groups={listed.data.groups} />
          <Grouped guides={ours} groups={listed.data.groups} />
          {theirs.length > 0 && (
            <section className="mt-2 flex flex-col gap-2">
              <SectionHeading>The project's plugins' guides</SectionHeading>
              <Listing guides={theirs} label="The project's plugins' guides" />
            </section>
          )}
        </>
      )}
    </>
  );
}

/** Where, from the top of the window, a heading has to pass for its section to be the one
 * being read. */
const READING_LINE = 120;

/** The heading of the section being read, as the window scrolls. */
function useReading(entries: Entry[], listed: boolean) {
  const [current, setCurrent] = useState<string>();
  useEffect(() => {
    if (!listed) return;
    let frame = 0;
    const measure = () => {
      frame = 0;
      const tops = entries.flatMap(({ id }) => {
        const heading = document.getElementById(id);
        return heading ? [{ id, top: heading.getBoundingClientRect().top }] : [];
      });
      // At the end of a page that scrolls, the last section is the one being read.
      const height = document.documentElement.scrollHeight;
      const atEnd = height > window.innerHeight && window.innerHeight + window.scrollY >= height - 2;
      setCurrent(reading(tops, READING_LINE, atEnd));
    };
    const later = () => {
      if (!frame) frame = requestAnimationFrame(measure);
    };
    measure();
    window.addEventListener("scroll", later, { passive: true });
    window.addEventListener("resize", later);
    return () => {
      window.removeEventListener("scroll", later);
      window.removeEventListener("resize", later);
      cancelAnimationFrame(frame);
    };
  }, [entries, listed]);
  return current;
}

/** The contents of a long guide, beside it, marking the section being read. */
function OnThisPage({ entries, current, top }: { entries: Entry[]; current: string | undefined; top: string | undefined }) {
  return (
    <nav className="toc" aria-labelledby="on-this-page">
      <h2 id="on-this-page">On this page</h2>
      <ol>
        {entries.map((entry) => (
          <li key={entry.id} className={entry.level === 3 ? "sub" : undefined}>
            <a href={`#${entry.id}`} aria-current={entry.id === current ? "location" : undefined}>
              {entry.text}
            </a>
          </li>
        ))}
      </ol>
      {top && (
        <p className="top">
          <a href={`#${top}`}>Back to top</a>
        </p>
      )}
    </nav>
  );
}

/** A guide, at the part its link named, with its contents beside it when it is long. */
function Shown({ guide }: { guide: Guide }) {
  const hash = useRouterState({ select: (state) => state.location.hash });
  const article = useRef<HTMLElement>(null);
  const entries = useMemo(() => contents(guide.content), [guide.content]);
  const listed = showsContents(entries);
  const current = useReading(entries, listed);
  const title = guide.content.find((part) => typeof part === "object" && part.tag === "h1");

  useEffect(() => {
    document.title = `${guide.title} · IoF`;
  }, [guide.title]);

  useEffect(() => {
    if (hash) article.current?.querySelector(`[id="${CSS.escape(hash)}"]`)?.scrollIntoView();
  }, [hash, guide]);

  // Its first heading is the page's.
  return (
    <div className={listed ? "reader listed" : "reader"}>
      <article ref={article} className="guide">
        <Content parts={guide.content} />
      </article>
      {listed && <OnThisPage entries={entries} current={current} top={typeof title === "object" ? title.id : undefined} />}
    </div>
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
