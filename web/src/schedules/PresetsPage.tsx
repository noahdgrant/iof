/** The rollout schedules plugin's presets: named steps, share and revert limit that a start
 * copies (IOF-387). Whoever may set any flag for all devices manages them; whoever may read
 * devices reads them (design/rollout-schedules.md, "Presets"). */
import { useQuery } from "@tanstack/react-query";
import { useState } from "react";

import { ChangeButton } from "../components/change-button.tsx";
import { Breadcrumb, PageHeading } from "../components/page-heading.tsx";
import { Table, TableCell, TableHead } from "../components/ui/table.tsx";
import { may, mayUnlimited, useSession } from "../lib/person.ts";
import { useProject } from "../lib/project.ts";
import { presetsQuery, RemovePreset, SavePreset } from "./dialogs.tsx";
import { ladder, rule, type Preset } from "./schedule.ts";

type Asked = "new" | { change: Preset } | { remove: Preset };

function PresetTable({ presets, ask }: { presets: Preset[]; ask: ((asked: Asked) => void) | undefined }) {
  return (
    <div className="rounded-lg border border-line bg-surface">
      <Table aria-label="Presets" className="min-w-[40rem] [&_tr:last-child>td]:border-b-0">
        <colgroup>
          <col width="22%" />
          <col />
          <col width="30%" />
          {ask && <col width="210px" />}
        </colgroup>
        <thead>
          <tr>
            <TableHead scope="col">Preset</TableHead>
            <TableHead scope="col">Steps</TableHead>
            <TableHead scope="col">Each step</TableHead>
            {ask && (
              <TableHead scope="col">
                <span className="sr-only">Changes</span>
              </TableHead>
            )}
          </tr>
        </thead>
        <tbody>
          {presets.map((preset) => (
            <tr key={preset.name} className="hover:bg-surface-hover">
              <TableCell className="truncate font-semibold" title={preset.name}>
                {preset.name}
              </TableCell>
              <TableCell className="text-xs [overflow-wrap:anywhere]">{ladder(preset.steps)}</TableCell>
              <TableCell className="text-xs">{rule(preset)}</TableCell>
              {ask && (
                <TableCell className="space-x-2 py-1.5 text-right whitespace-nowrap">
                  <ChangeButton offer="Change preset" of={preset.name} aria-label={`Change ${preset.name}`} onClick={() => ask({ change: preset })}>
                    Change
                  </ChangeButton>
                  <ChangeButton offer="Remove preset" of={preset.name} variant="warning" aria-label={`Remove ${preset.name}`} onClick={() => ask({ remove: preset })}>
                    Remove
                  </ChangeButton>
                </TableCell>
              )}
            </tr>
          ))}
        </tbody>
      </Table>
    </div>
  );
}

export function PresetsPage() {
  const project = useProject();
  const { data: session } = useSession(project);
  const [asked, setAsked] = useState<Asked>();
  const reads = may(session, "devices.read");
  const on = session?.schedules ?? false;
  const read = useQuery({ ...presetsQuery(project, session?.csrf ?? "", on && reads) });
  const crumbs = <Breadcrumb to="/schedules" list="Rollout schedules" name="Presets" project={project} />;
  if (!session) {
    return (
      <>
        {crumbs}
        <PageHeading title="Presets" />
      </>
    );
  }
  // The server holds these to setting any flag at all devices, limited neither to groups nor
  // to owned flags.
  const manages = on && mayUnlimited(session, "flags.set-all");
  const context = { project, csrf: session.csrf, onClose: () => setAsked(undefined) };
  const presets = read.data?.presets;
  return (
    <>
      {crumbs}
      <header className="-mt-1 flex min-h-8 flex-wrap items-center gap-2.5">
        <PageHeading title="Presets" />
        <span className="mr-auto" />
        {manages && (
          <ChangeButton offer="New preset" variant="primary" onClick={() => setAsked("new")}>
            New
          </ChangeButton>
        )}
      </header>
      <p className="text-ink-muted">A preset is the steps, share and revert limit a schedule can start from. A schedule copies them when it starts.</p>
      {!on && <p>Rollout schedules are not on in this project. An install admin turns on their plugin.</p>}
      {on && !reads && <p>You can't see presets.</p>}
      {read.isError && <p role="alert">{read.error.message}</p>}
      {on && reads && read.isPending && <p>Loading…</p>}
      {presets?.length === 0 && <p className="rounded-lg border border-line bg-surface px-3 py-4">No presets yet.</p>}
      {presets && presets.length > 0 && <PresetTable presets={presets} ask={manages ? setAsked : undefined} />}
      {asked === "new" && <SavePreset {...context} />}
      {typeof asked === "object" && "change" in asked && <SavePreset {...context} preset={asked.change} />}
      {typeof asked === "object" && "remove" in asked && <RemovePreset {...context} preset={asked.remove} />}
    </>
  );
}
