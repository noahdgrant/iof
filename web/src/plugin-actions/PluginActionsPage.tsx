/** The actions of the plugins on in the project that are offered here, not on a flag's page:
 * a form for each, made from what the plugin describes (IOF-230). */
import { Link } from "@tanstack/react-router";

import { PageHeader } from "../components/page-heading.tsx";
import { useSession } from "../lib/person.ts";
import { useProject } from "../lib/project.ts";
import { ActionForm } from "./ActionForm.tsx";
import { offered, usePluginActions } from "./actions.ts";

export function PluginActionsPage() {
  const project = useProject();
  const { data: session } = useSession(project);
  const read = usePluginActions(project, { enabled: session?.role !== null && session !== undefined });
  if (!session) return <PageHeader title="Plugin actions" />;
  const plugins = read.data && offered(read.data, "project", session);
  return (
    <>
      <PageHeader title="Plugin actions" />
      {session.role === null && <p>You have no role in this project.</p>}
      {read.isError && <p role="alert">{read.error.message}</p>}
      {read.isPending && session.role !== null && <p>Loading…</p>}
      {plugins?.length === 0 && (
        <p className="rounded-lg border border-line bg-surface px-3 py-4">
          No plugin on in this project has actions you can run here. An install admin installs plugins and turns them on.
        </p>
      )}
      {plugins?.map(([plugin, actions]) => (
        <section key={plugin} aria-label={plugin} className="flex flex-col gap-3">
          <h2 className="mt-2.5 text-[15px] font-semibold">
            {session.install_admin ? (
              <Link to="/plugins/$name" params={{ name: plugin }} search={{ project }} className="no-underline hover:underline">
                {plugin}
              </Link>
            ) : (
              plugin
            )}
          </h2>
          {actions.map((action) => (
            <ActionForm key={action.name} action={action} where={{ project, session }} />
          ))}
        </section>
      ))}
    </>
  );
}
