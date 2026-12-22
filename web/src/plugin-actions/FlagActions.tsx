/** The actions of the plugins on in the project that are offered on a flag's page, each a
 * form for that flag. A plugin whose own pages offer its actions has its own controls on the
 * page instead, such as a flag's schedule. Nothing shows where there are none. */
import type { Session } from "../api/client.ts";
import { SectionHeading } from "../components/page-heading.tsx";
import type { Flag } from "../flags/describe.ts";
import { ActionForm } from "./ActionForm.tsx";
import { offered, usePluginActions } from "./actions.ts";
import { WITH_PAGES_OF_ITS_OWN } from "./own-pages.ts";

export function FlagActions({ flag, project, session }: { flag: Flag; project: string | undefined; session: Session }) {
  const read = usePluginActions(project, { enabled: session.level !== null });
  // A closed flag takes no setting, and a member sets only the flags they own.
  const sets = flag.state === "active" && (session.level !== "member" || flag.owned === true);
  const plugins = read.data
    ? offered(read.data, "flag", session).flatMap(([plugin, actions]) => {
        if (plugin in WITH_PAGES_OF_ITS_OWN) return [];
        const left = actions.filter(({ needs }) => sets || needs === "reading");
        return left.length > 0 ? [[plugin, left] as const] : [];
      })
    : [];
  if (read.isError) return <p role="alert">{read.error.message}</p>;
  if (plugins.length === 0) return null;
  return (
    <section aria-label="Plugin actions" className="flex flex-col gap-3">
      <div>
        <SectionHeading>Plugin actions</SectionHeading>
        <p className="text-xs text-ink-muted">What the plugins on in this project can do with it.</p>
      </div>
      {plugins.map(([plugin, actions]) => (
        <div key={plugin} className="flex flex-col gap-3">
          {plugins.length > 1 && <p className="text-xs font-medium text-ink-muted">From {plugin}</p>}
          {actions.map((action) => (
            <ActionForm key={`${plugin} ${action.name}`} action={action} flag={flag.name} where={{ project, session }} />
          ))}
        </div>
      ))}
    </section>
  );
}
