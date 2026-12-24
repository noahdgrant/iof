/** What each release of IoF changed, one release at a time, up to the version the server runs,
 * which is the one shown first, with the others to pick from beside it (design/ui.md,
 * "Release notes"). */
import { Link, useNavigate, useParams } from "@tanstack/react-router";

import type { components } from "../api/schema";
import { field } from "../components/form.tsx";
import { PageHeading } from "../components/page-heading.tsx";
import { cn } from "../lib/cn.ts";
import { useProject } from "../lib/project.ts";
import { Content } from "./Content.tsx";
import { useReleaseNotes, useReleases } from "./reads.ts";

type Release = components["schemas"]["Release"];
type Notes = components["schemas"]["ReleaseNotes"];

/** A release's day, such as Dec 24, 2026, the same day in every time zone. */
const day = (date: string) => new Date(`${date}T00:00:00Z`).toLocaleDateString(undefined, { dateStyle: "medium", timeZone: "UTC" });

function Breaking() {
  return <span className="rounded border border-warn/35 bg-warn-soft px-1.5 text-[11px] whitespace-nowrap text-warn">Breaking</span>;
}

/** Every release, to pick one, beside the notes on a wide window. */
function Releases({ releases, running, shown }: { releases: Release[]; running: string; shown: string | undefined }) {
  const project = useProject();
  return (
    <nav className="toc releases" aria-labelledby="releases">
      <h2 id="releases">Releases</h2>
      <ol>
        {releases.map(({ version, date, breaking }) => (
          <li key={version}>
            <Link
              to="/release-notes/$version"
              params={{ version }}
              search={{ project }}
              // The page with no version in its address shows the running one, so this says which is shown.
              aria-current={version === shown ? "page" : undefined}
            >
              <span className="font-medium">{version}</span>
              {breaking && <Breaking />}
              <span className="w-full text-xs font-normal text-ink-muted">
                {day(date)}
                {version === running && " · this server"}
              </span>
            </Link>
          </li>
        ))}
      </ol>
    </nav>
  );
}

/** The same choice on a window with no room beside the notes. */
function Pick({ releases, running, shown }: { releases: Release[]; running: string; shown: string | undefined }) {
  const project = useProject();
  const navigate = useNavigate();
  return (
    <div className="text-sm min-[1100px]:hidden">
      <label htmlFor="release">Release</label>
      <select
        id="release"
        className={cn(field, "block")}
        value={shown}
        onChange={(event) => void navigate({ to: "/release-notes/$version", params: { version: event.target.value }, search: { project } })}
      >
        {!releases.some(({ version }) => version === shown) && <option value={shown}>{shown}</option>}
        {releases.map(({ version, date, breaking }) => (
          <option key={version} value={version}>
            {[version, day(date), version === running && "this server", breaking && "breaking"].filter(Boolean).join(" · ")}
          </option>
        ))}
      </select>
    </div>
  );
}

function Shown({ notes, running }: { notes: Notes; running: string | undefined }) {
  return (
    <>
      <div className="flex flex-wrap items-baseline gap-x-3 gap-y-1 border-b border-line pb-3">
        <h2 className="text-[21px] font-semibold">{notes.version}</h2>
        <span className="text-sm text-ink-muted">
          {day(notes.date)}
          {notes.version === running && " · this server runs it"}
        </span>
        {notes.changes && (
          <a href={notes.changes} rel="noreferrer" className="ml-auto text-sm">
            Every change on GitHub
          </a>
        )}
      </div>
      <Content parts={notes.content} />
    </>
  );
}

export function ReleaseNotesPage() {
  const project = useProject();
  const { version } = useParams({ strict: false }) as { version?: string };
  const releases = useReleases(project);
  const shown = version ?? releases.data?.version;
  const notes = useReleaseNotes(project, shown);
  const failed = releases.error ?? notes.error;
  const picking = releases.data && { releases: releases.data.releases, running: releases.data.version, shown };
  return (
    <div className="reader listed">
      <article className="guide">
        <PageHeading title="Release notes" />
        {picking && <Pick {...picking} />}
        {failed ? <p role="alert">{failed.message}</p> : notes.data ? <Shown notes={notes.data} running={releases.data?.version} /> : <p>Loading…</p>}
      </article>
      {picking && <Releases {...picking} />}
    </div>
  );
}
