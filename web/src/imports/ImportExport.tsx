/** Import and export, each offered to whoever the server may let use it (docs/import.md,
 * "What it needs"). */
import { useState } from "react";

import { answered, operator, type Session } from "../api/client.ts";
import { ChangeButton } from "../components/change-button.tsx";
import { Dialog, Failure } from "../components/dialog.tsx";
import { Button } from "../components/ui/button.tsx";
import { mayEverywhere, mayUnlimited } from "../lib/person.ts";
import { ImportDialog } from "./ImportDialog.tsx";

/** Any of these can be a change of a file. The server checks what each line needs. */
const CHANGES = ["flags.create", "flags.close", "flags.limits", "flags.set", "flags.set-all", "flags.disable", "groups.manage"];

export const mayImport = (session: Session) => CHANGES.some((permission) => mayUnlimited(session, permission));

/** How long a file is kept for the browser to save. */
const SAVING_MS = 60_000;

function save(file: Blob, name: string) {
  const link = document.createElement("a");
  link.href = URL.createObjectURL(file);
  link.download = name;
  link.click();
  setTimeout(() => URL.revokeObjectURL(link.href), SAVING_MS);
}

function Export({ session, project }: { session: Session; project: string | undefined }) {
  const [reading, setReading] = useState(false);
  const [failed, setFailed] = useState<string>();
  const start = async () => {
    if (reading) return;
    setReading(true);
    try {
      // The server's own bytes, since two exports are compared as text.
      const file = await answered(operator(project).GET("/v1/export", { parseAs: "blob" }));
      save(file, `iof-${session.project}.json`);
    } catch (error) {
      setFailed(error instanceof Error ? error.message : String(error));
    }
    setReading(false);
  };
  return (
    <>
      {/* Not disabled while it reads, which would take the focus from it. */}
      <ChangeButton offer="Export" variant="quiet" aria-busy={reading} onClick={() => void start()}>
        {reading ? "Exporting…" : "Export"}
      </ChangeButton>
      {failed !== undefined && (
        <Dialog title="Not exported" project={project} onClose={() => setFailed(undefined)}>
          <Failure message={failed} />
          <div className="mt-4 flex justify-end">
            <Button data-start onClick={() => setFailed(undefined)}>
              Close
            </Button>
          </div>
        </Dialog>
      )}
    </>
  );
}

export function ImportExport({ session, project }: { session: Session; project: string | undefined }) {
  const [importing, setImporting] = useState(false);
  return (
    <>
      {mayEverywhere(session, "devices.read") && <Export session={session} project={project} />}
      {mayImport(session) && (
        <ChangeButton offer="Import" onClick={() => setImporting(true)}>
          Import
        </ChangeButton>
      )}
      {importing && <ImportDialog project={project} csrf={session.csrf} readsDevices={mayEverywhere(session, "devices.read")} onClose={() => setImporting(false)} />}
    </>
  );
}
