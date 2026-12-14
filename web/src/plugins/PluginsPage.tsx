/** The install's plugins: whether each runs, who signed it and what its calls use; and the
 * publishers whose plugins are let in. */
import { Link } from "@tanstack/react-router";
import { useState } from "react";

import { Ago } from "../components/ago.tsx";
import { ChangeButton } from "../components/change-button.tsx";
import { PageHeader } from "../components/page-heading.tsx";
import { Badge } from "../components/ui/badge.tsx";
import { Table, TableCell, TableHead } from "../components/ui/table.tsx";
import { useSession } from "../lib/person.ts";
import { useProject } from "../lib/project.ts";
import { signedBy, state, uses, type Plugin } from "./describe.ts";
import { InstallPlugin } from "./install.tsx";
import { Publishers } from "./publishers.tsx";
import { usePlugins } from "./reads.ts";

function Row({ plugin, project }: { plugin: Plugin; project: string | undefined }) {
  const { words, kind } = state(plugin);
  const signed = signedBy(plugin.signed_by);
  const { memory, time } = uses(plugin);
  return (
    <tr className="hover:bg-surface-hover">
      <TableCell>
        <Link
          to="/plugins/$name"
          params={{ name: plugin.name }}
          search={{ project }}
          title={plugin.name}
          className="block truncate font-semibold text-primary no-underline hover:underline"
        >
          {plugin.name}
        </Link>
        <span className="block truncate text-xs text-ink-muted" title={plugin.summary}>
          {plugin.summary}
        </span>
      </TableCell>
      <TableCell>
        <Badge kind={kind}>{words}</Badge>
        {plugin.failure && (
          <span className="block truncate text-xs text-ink-muted" title={plugin.failure.reason}>
            {plugin.failure.reason}
          </span>
        )}
      </TableCell>
      <TableCell>
        <span className="flex items-baseline gap-2 truncate" title={signed.words}>
          {signed.kind ? <Badge kind={signed.kind}>{signed.words}</Badge> : signed.words}
        </span>
        {plugin.version !== null && <span className="block truncate text-xs text-ink-muted">Version {plugin.version}</span>}
      </TableCell>
      <TableCell className="text-xs tabular-nums">{memory}</TableCell>
      <TableCell className="text-xs tabular-nums">{time}</TableCell>
      <TableCell>
        <Ago at={plugin.installed_at} />
      </TableCell>
    </tr>
  );
}

export function PluginsPage() {
  const project = useProject();
  const { data: session } = useSession(project);
  const admin = session?.install_admin ?? false;
  const { data, error } = usePlugins(admin);
  const [installing, setInstalling] = useState(false);
  if (!session) return <PageHeader title="Plugins" />;
  if (!admin) {
    return (
      <>
        <PageHeader title="Plugins" />
        <p>Only install admins can see plugins.</p>
      </>
    );
  }
  return (
    <>
      <PageHeader title="Plugins">
        <ChangeButton offer="Install plugin" variant="primary" onClick={() => setInstalling(true)}>
          Install
        </ChangeButton>
      </PageHeader>
      {error && <p role="alert">{error.message}</p>}
      {!data && !error && <p>Loading…</p>}
      {data && (
        <div className="rounded-lg border border-line bg-surface">
          {data.length === 0 ? (
            <p className="px-3 py-4">No plugins yet.</p>
          ) : (
            <Table aria-label="Plugins" className="min-w-[52rem] [&_tr:last-child>td]:border-b-0">
              <colgroup>
                <col />
                <col width="20%" />
                <col width="17%" />
                <col width="12%" />
                <col width="12%" />
                <col width="11%" />
              </colgroup>
              <thead>
                <tr>
                  <TableHead scope="col">Plugin</TableHead>
                  <TableHead scope="col">State</TableHead>
                  <TableHead scope="col">Publisher</TableHead>
                  <TableHead scope="col">Memory of a call</TableHead>
                  <TableHead scope="col">Time of a call</TableHead>
                  <TableHead scope="col">Installed</TableHead>
                </tr>
              </thead>
              <tbody>
                {data.map((plugin) => (
                  <Row key={plugin.id} plugin={plugin} project={project} />
                ))}
              </tbody>
            </Table>
          )}
        </div>
      )}
      <Publishers project={project} csrf={session.csrf} />
      {installing && <InstallPlugin project={project} csrf={session.csrf} onClose={() => setInstalling(false)} />}
    </>
  );
}
