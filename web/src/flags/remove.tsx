/** Deleting a flag, which is for one made by mistake. Closing is how a flag is finished
 * with, so this sits apart, says so, and asks for the flag's name. */
import { useNavigate } from "@tanstack/react-router";
import { useState } from "react";

import { operator } from "../api/client.ts";
import { Button } from "../components/ui/button.tsx";
import { count, type DeviceCounts } from "./cells.tsx";
import { useDeclared } from "./declared.tsx";
import { Dialog, devicesWord, Failure, useMake, type Context } from "./dialogs.tsx";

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
  // The flag's page is gone with it, so the list takes its place.
  const making = useMake(() => void navigate({ to: "/flags", search: { project } }));
  const declaring = declared.data?.declaring ?? 0;
  const unread = readsDevices && !declared.data;
  const confirmed = typed === name && (declaring === 0 || anyway) && !unread && !dropped;

  return (
    <Dialog title={`Delete ${name}`} project={project} onClose={onClose} className="w-[min(520px,94%)]">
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
            Turns it off on {count.format(counts.on_for)} {devicesWord(counts.on_for)} at their next check-in.
          </li>
        )}
        {unread || !readsDevices ? (
          <li>
            {readsDevices ? "Reading which devices declare it…" : "You can't see which devices declare it."} If any device ever did, the name
            can never be used again.
          </li>
        ) : declaring > 0 ? (
          <li>
            {count.format(declaring)} {devicesWord(declaring)} still {declaring === 1 ? "declares" : "declare"} it. The name can never be used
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
      <label className="block text-xs text-ink-muted">
        Type <b className="font-mono text-ink">{name}</b> to confirm
        <input
          className="mt-1 w-full rounded-md border border-outline bg-surface px-2.5 py-1.5 font-mono text-ink"
          value={typed}
          onChange={(event) => setTyped(event.target.value)}
          autoComplete="off"
          spellCheck={false}
        />
      </label>
      {dropped && <p className="mt-2 text-ink-muted">The server can't delete a flag closed as dropped yet.</p>}
      <Failure message={making.failed ?? declared.error?.message} />
      <div className="mt-4 flex justify-end gap-2">
        <Button data-start onClick={onClose}>
          Cancel
        </Button>
        <Button
          variant="danger"
          disabled={!confirmed || making.busy}
          onClick={() =>
            void making.make(() =>
              operator(project).DELETE("/v1/flags/{name}", { params: { path: { name } }, headers: { "X-IoF-CSRF": csrf } }),
            )
          }
        >
          Delete
        </Button>
      </div>
    </Dialog>
  );
}
