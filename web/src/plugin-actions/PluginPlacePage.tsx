/** A plugin's place in the project: a form for each of its project-wide actions the person may
 * run, made from what the plugin describes (IOF-230, IOF-393), under the title of its guide. */
import { Link, useParams } from "@tanstack/react-router";

import { PageHeader, SectionHeading } from "../components/page-heading.tsx";
import { Button } from "../components/ui/button.tsx";
import { useSession } from "../lib/person.ts";
import { useProject } from "../lib/project.ts";
import { ActionForm } from "./ActionForm.tsx";
import { placeOf, usePlaceReads } from "./places.ts";

const NOTE = "max-w-[68ch] rounded-lg border border-line bg-surface px-3 py-4";

export function PluginPlacePage() {
  const { plugin = "" } = useParams({ strict: false });
  const project = useProject();
  const { data: session } = useSession(project);
  const { actions, guides, settled } = usePlaceReads(project, session);
  if (!session) return <PageHeader title={plugin} />;
  if (session.role === null) {
    return (
      <>
        <PageHeader title={plugin} />
        <p>You have no role in this project.</p>
      </>
    );
  }
  if (actions.isError) {
    return (
      <>
        <PageHeader title={plugin} />
        <p role="alert">{actions.error.message}</p>
      </>
    );
  }
  if (!actions.data || !settled) {
    return (
      <>
        <PageHeader title={plugin} />
        <p>Loading…</p>
      </>
    );
  }
  const here = placeOf(actions.data, guides, session, plugin);
  if (here.is !== "here") {
    const why = {
      off: `${here.title} is not on in this project, so it offers nothing here. An install admin turns its plugin on.`,
      "own-pages": `${here.title} offers its actions on pages of its own, in the rail under Release.`,
      nothing: `${here.title} offers nothing here that your role may run.`,
    }[here.is];
    return (
      <>
        <PageHeader title={here.title} />
        <p className={NOTE}>{why}</p>
      </>
    );
  }
  const count = here.actions.length;
  return (
    <>
      <PageHeader title={here.title}>
        {here.guided && (
          <Button asChild variant="quiet">
            <Link to="/docs/plugins/$plugin" params={{ plugin }} search={{ project }} className="no-underline">
              Read its guide
            </Link>
          </Button>
        )}
      </PageHeader>
      {here.summary && <p className="max-w-[68ch]">{here.summary}</p>}
      <p className="flex flex-wrap gap-x-4 gap-y-1 text-xs text-ink-muted">
        <span>
          Plugin{" "}
          {session.install_admin ? (
            <Link to="/plugins/$name" params={{ name: plugin }} search={{ project }} className="font-mono">
              {plugin}
            </Link>
          ) : (
            <span className="font-mono">{plugin}</span>
          )}
        </span>
        <span>{count === 1 ? "1 action" : `${count} actions`}</span>
      </p>
      <SectionHeading>Actions</SectionHeading>
      <div className="grid grid-cols-[repeat(auto-fill,minmax(min(100%,380px),1fr))] items-start gap-3">
        {here.actions.map((action) => (
          <ActionForm key={action.name} action={action} where={{ project, session }} />
        ))}
      </div>
    </>
  );
}
