/** IoF's release notes, as of the version the server runs, its release first: the
 * repository's CHANGELOG.md, shown as a guide is (design/ui.md, "Release notes"). */
import { PageHeading } from "../components/page-heading.tsx";
import { useProject } from "../lib/project.ts";
import { Content } from "./Content.tsx";
import type { Part } from "./parts.ts";
import { useReleaseNotes } from "./reads.ts";

/** The notes without their own title, which the page's heading stands for. */
const releases = (content: Part[]) => content.filter((part) => typeof part === "string" || part.tag !== "h1");

export function ReleaseNotesPage() {
  const notes = useReleaseNotes(useProject());
  return (
    <div className="reader">
      <article className="guide">
        <PageHeading title="Release notes" />
        {notes.isPending && <p>Loading…</p>}
        {notes.isError && <p role="alert">{notes.error.message}</p>}
        {notes.data && (
          <>
            <p>What changed in each release of IoF, newest first, from {notes.data.version}, the version this server runs.</p>
            <Content parts={releases(notes.data.content)} />
          </>
        )}
      </article>
    </div>
  );
}
