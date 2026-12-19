/** Adding and removing a standing exclusion on the Standards page, each shown flag by flag
 * before it is made (IOF-400). Adding only turns devices off; removing is put to the decision
 * hooks, and a hook's denial is shown in the dialog with the API's words. */
import { useQuery } from "@tanstack/react-query";
import { useState } from "react";

import { answered, operator } from "../api/client.ts";
import { Combobox } from "../components/combobox.tsx";
import { ChangeDialog, PREVIEW, type Context } from "../components/dialog.tsx";
import { field, Labelled } from "../components/form.tsx";
import { useGroupSearch } from "../lib/reads.ts";
import { useSettled } from "../lib/settled.ts";
import { keptNote, previewed, previewSummary, type StandingChange, type StandingExclusion, type StandingPreview } from "./standing.ts";

/** What the change does, read when the group is chosen, and not again while the person reads
 * it. The server refuses a person who may not read devices. */
function usePreview(group: string | undefined, change: StandingChange, { project, csrf }: Context, reads: boolean) {
  return useQuery({
    gcTime: 0,
    refetchInterval: false,
    refetchOnWindowFocus: false,
    queryKey: [PREVIEW, project, "standing-exclusion", group, change],
    enabled: group !== undefined && reads,
    queryFn: () =>
      answered(
        operator(project).POST("/v1/standing-exclusions/{group}/preview", {
          params: { path: { group: group! } },
          headers: { "X-IoF-CSRF": csrf },
          body: { change },
        }),
      ),
  });
}

/** Each flag the change turns on or off for some device, and for an addition the note on the
 * flags closed as kept it reaches. */
function Outcome({ preview, change, reads }: { preview: StandingPreview | undefined; change: StandingChange; reads: boolean }) {
  if (!reads) return <p className="text-ink-muted">You can't see devices, so there are no numbers to show.</p>;
  if (!preview) return <p className="text-ink-muted">Counting devices…</p>;
  const flags = previewed(preview, change);
  return (
    <>
      <p className="mb-1.5">{previewSummary(preview, change)}</p>
      {preview.closed_as_kept && (
        <p className="mb-1.5 rounded-md border border-warn/35 px-3 py-2 text-warn">
          {keptNote(preview.closed_as_kept)}
        </p>
      )}
      {flags.length > 0 && (
        <ul aria-label="What it does to each flag" className="max-h-56 overflow-y-auto text-xs">
          {flags.map(({ flag, says, kept }) => (
            <li key={flag} className="mb-1.5 break-words">
              <span className="font-mono font-semibold">{flag}</span>
              {kept && " (closed as kept)"}: <span className="text-ink-muted">{says}</span>
            </li>
          ))}
        </ul>
      )}
    </>
  );
}

/** Makes a group a standing exclusion, with a note of why. */
export function AddExclusion(props: Context & { taken: string[]; readsDevices: boolean }) {
  const { taken, readsDevices, project, csrf, onClose } = props;
  const [typed, setTyped] = useState("");
  const [why, setWhy] = useState("");
  const group = typed.trim();
  const settled = useSettled(group);
  const has = taken.includes(group);
  const chosen = group !== "" && group === settled && !has ? group : undefined;
  const preview = usePreview(chosen, "add", props, readsDevices);
  const found = useGroupSearch(project, settled, { enabled: readsDevices });
  const choices = (found.data?.groups.map(({ name }) => name) ?? []).filter((name) => !taken.includes(name));
  const refused = has ? `The group ${group} is a standing exclusion already.` : chosen ? preview.error?.message : undefined;
  return (
    <ChangeDialog
      title="Add a standing exclusion"
      project={project}
      onClose={onClose}
      className="w-[min(560px,94%)]"
      label="Add"
      danger
      ready={chosen !== undefined && why.trim() !== "" && (!readsDevices || preview.isSuccess)}
      refused={refused}
      change={() =>
        operator(project).PUT("/v1/standing-exclusions/{group}", {
          params: { path: { group: chosen! } },
          headers: { "X-IoF-CSRF": csrf },
          body: { why: why.trim() },
        })
      }
    >
      <p className="mb-3 text-ink-muted">
        Every flag of the project is then off for each device the group holds, whatever its settings, a freeze or a closing as kept say,
        and so is every flag made later.
      </p>
      <Labelled label="Group">
        <Combobox data-start required spellCheck={false} className={field} value={typed} choices={choices} onChange={setTyped} />
      </Labelled>
      <Labelled label="Why">
        <textarea required rows={2} className={field} value={why} onChange={(event) => setWhy(event.target.value)} />
      </Labelled>
      <div className="min-h-5" aria-live="polite">
        {chosen !== undefined && <Outcome preview={preview.data} change="add" reads={readsDevices} />}
      </div>
    </ChangeDialog>
  );
}

/** Takes a group off the standing exclusions, which turns flags on where their settings do. */
export function RemoveExclusion(props: Context & { exclusion: StandingExclusion; readsDevices: boolean }) {
  const { exclusion, readsDevices, project, csrf, onClose } = props;
  const { group } = exclusion;
  const preview = usePreview(group, "remove", props, readsDevices);
  return (
    <ChangeDialog
      title={`Remove the standing exclusion ${group}`}
      project={project}
      onClose={onClose}
      className="w-[min(560px,94%)]"
      label="Remove"
      danger
      ready={!readsDevices || preview.isSuccess}
      refused={preview.error?.message}
      change={() =>
        operator(project).DELETE("/v1/standing-exclusions/{group}", { params: { path: { group } }, headers: { "X-IoF-CSRF": csrf } })
      }
    >
      <p className="mb-2 text-ink-muted">
        Its devices then get each flag as its settings say. Each flag it turns on for some device is put to the project's decision
        hooks first, and one denial refuses it.
      </p>
      <div className="min-h-5" aria-live="polite">
        <Outcome preview={preview.data} change="remove" reads={readsDevices} />
      </div>
    </ChangeDialog>
  );
}
