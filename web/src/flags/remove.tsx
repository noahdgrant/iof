/** Deleting a flag, which is for one made by mistake. Closing is how a flag is finished
 * with, so this sits apart, says so, and asks for the flag's name. */
import { useNavigate } from "@tanstack/react-router";
import { useState } from "react";

import { operator } from "../api/client.ts";
import { ChangeDialog, type Context } from "../components/dialog.tsx";
import { field, Labelled } from "../components/form.tsx";
import { Button } from "../components/ui/button.tsx";
import { count, devicesWord } from "../lib/count.ts";
import { useReach } from "./dialogs.tsx";

export function DeleteFlag(
  props: Context & {
    name: string;
    readsDevices: boolean;
    closeInstead: (() => void) | undefined;
  },
) {
  const { name, readsDevices, closeInstead, project, csrf, onClose } = props;
  const navigate = useNavigate();
  // With force, so that it answers what deleting does where devices declare the flag too.
  const preview = useReach(name, { change: "delete", force: true }, props);
  const [typed, setTyped] = useState("");
  const [anyway, setAnyway] = useState(false);
  const { turns_off: off = 0, declaring = 0 } = preview.data?.effect ?? {};
  // A person who may not read devices is told to force it by the server's refusal alone.
  const asksForce = declaring > 0 || !readsDevices;
  const confirmed = preview.isSuccess && typed === name && (declaring === 0 || anyway);

  return (
    <ChangeDialog
      title={`Delete ${name}`}
      project={project}
      onClose={onClose}
      className="w-[min(520px,94%)]"
      label="Delete"
      danger
      ready={confirmed}
      refused={preview.error?.message}
      change={() => operator(project).DELETE("/v1/flags/{name}", { params: { path: { name }, query: { force: anyway } }, headers: { "X-IoF-CSRF": csrf } })}
      // The flag's page is gone with it, so the list takes its place.
      goTo={() => navigate({ to: "/flags", search: { project } })}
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
      <ul aria-live="polite" className="mb-3 list-disc pl-5">
        {off > 0 && (
          <li>
            Turns it off on {count(off)} {devicesWord(off)} at {off === 1 ? "its" : "their"} next check-in.
          </li>
        )}
        {declaring > 0 && (
          <li>
            {count(declaring)} {devicesWord(declaring)} still {declaring === 1 ? "declares" : "declare"} it.
          </li>
        )}
        {preview.data && (
          <li>
            {preview.data.name_stays_taken
              ? "Devices have declared it, so the name can never be used again."
              : "No device has ever declared it, so the name can be used again."}
          </li>
        )}
      </ul>
      {asksForce && (
        <label className="mb-3 flex items-baseline gap-2">
          <input type="checkbox" checked={anyway} onChange={(event) => setAnyway(event.target.checked)} />
          {declaring > 0 ? "Delete it although devices still declare it" : "Delete it even if devices still declare it"}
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
    </ChangeDialog>
  );
}
