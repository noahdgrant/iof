/** Deleting a flag, which is for one made by mistake. Closing is how a flag is finished
 * with, so this sits apart, says so, and asks for the flag's name. */
import { useNavigate } from "@tanstack/react-router";
import { useState } from "react";

import { operator } from "../api/client.ts";
import { ChangeDialog, type Context } from "../components/dialog.tsx";
import { field, Labelled } from "../components/form.tsx";
import { Button } from "../components/ui/button.tsx";
import { count, devicesWord } from "../lib/count.ts";
import type { DeviceCounts } from "./cells.tsx";
import { useDeclared } from "./declared.tsx";

export function DeleteFlag(
  props: Context & {
    name: string;
    dropped: boolean;
    counts: DeviceCounts | undefined;
    readsDevices: boolean;
    closeInstead: (() => void) | undefined;
  },
) {
  const { name, dropped, counts, readsDevices, closeInstead, project, csrf, onClose } = props;
  const navigate = useNavigate();
  const declared = useDeclared(name, project, readsDevices);
  const [typed, setTyped] = useState("");
  const [anyway, setAnyway] = useState(false);
  const declaring = declared.data?.declaring ?? 0;
  const unread = readsDevices && !declared.data;
  const confirmed = typed === name && (declaring === 0 || anyway) && !unread && !dropped;

  return (
    <ChangeDialog
      title={`Delete ${name}`}
      project={project}
      onClose={onClose}
      className="w-[min(520px,94%)]"
      label="Delete"
      danger
      ready={confirmed}
      refused={declared.error?.message}
      change={() => operator(project).DELETE("/v1/flags/{name}", { params: { path: { name } }, headers: { "X-IoF-CSRF": csrf } })}
      // The flag's page is gone with it, so the list takes its place.
      leave={() => navigate({ to: "/flags", search: { project } })}
    >
      <div className="mb-3 rounded-md border border-warn bg-warn-soft px-3 py-2.5 text-warn">
        <p className="font-semibold">Delete only a flag made by mistake.</p>
        <p>To finish with a flag, close it. That keeps its record, keeps answering devices on older firmware, and can be undone. Deleting can't.</p>
        {closeInstead && (
          <Button className="mt-2" variant="primary" onClick={closeInstead}>
            Close it instead
          </Button>
        )}
      </div>
      <ul className="mb-3 list-disc pl-5">
        {counts && counts.on_for > 0 && (
          <li>
            Turns it off on {count(counts.on_for)} {devicesWord(counts.on_for)} at their next check-in.
          </li>
        )}
        {unread || !readsDevices ? (
          <li>
            {readsDevices ? "Reading which devices declare it…" : "You can't see which devices declare it."} If any device ever did, the name
            can never be used again.
          </li>
        ) : declaring > 0 ? (
          <li>
            {count(declaring)} {devicesWord(declaring)} still {declaring === 1 ? "declares" : "declare"} it. The name can never be used
            again.
          </li>
        ) : (
          <li>No device declares it now. If one ever did, the name can never be used again.</li>
        )}
      </ul>
      {declaring > 0 && (
        <label className="mb-3 flex items-baseline gap-2">
          <input type="checkbox" checked={anyway} onChange={(event) => setAnyway(event.target.checked)} />
          Delete it although devices still declare it
        </label>
      )}
      <Labelled
        label={
          <>
            Type <b className="font-mono text-ink">{name}</b> to confirm
          </>
        }
      >
        <input className={`${field} font-mono`} value={typed} onChange={(event) => setTyped(event.target.value)} autoComplete="off" spellCheck={false} />
      </Labelled>
      {dropped && <p className="mt-2 text-ink-muted">The server can't delete a flag closed as dropped yet.</p>}
    </ChangeDialog>
  );
}
