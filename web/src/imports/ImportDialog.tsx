/** Imports a file: chosen, compared by the server with the project, shown, and made only once
 * the person confirms what was shown (IOF-276). The file is read once and held in memory, so
 * what is imported is what was compared, whatever happens to it on disk. */
import { useQueryClient } from "@tanstack/react-query";
import { useState, type DragEvent, type ReactNode } from "react";

import { operator, refusal } from "../api/client.ts";
import { Dialog, Failure, type Context } from "../components/dialog.tsx";
import { Badge } from "../components/ui/badge.tsx";
import { Button } from "../components/ui/button.tsx";
import { cn } from "../lib/cn.ts";
import { count } from "../lib/count.ts";
import { disabledIn, sections, takesAway, unchanged, type Imported, type Section } from "./changes.ts";
import { Sections } from "./Sections.tsx";

interface Chosen {
  name: string;
  bytes: Blob;
  text: string;
}

interface Refused {
  message: string;
  /** The line of the file at fault, where one is. */
  line?: number;
}

type Step =
  | { at: "pick"; failed?: string }
  | { at: "comparing"; name: string }
  | { at: "refused"; file: Chosen; refused: Refused }
  | { at: "shown"; file: Chosen; preview: Imported; shown: Section[]; notice?: string }
  | { at: "done"; changes: number };

const CHANGED = "The project changed after this was shown, so nothing was imported. This is what the file would change now.";
/** The dry run's digest also holds what devices have now from the settings a change replaces. */
const CHANGED_BENEATH =
  "The project changed after this was shown, so nothing was imported. The changes are the same, but what devices have before them is not. Check them and import again.";
const LOST = "No answer came back, so the import may have been made. This is what the file would still change.";

/** A server may close the connection on a body it won't take before the browser has its answer. */
const TOO_LARGE = "The server closes the connection on a file larger than its max_body_bytes: split a large file, or raise that.";

/** Why a file was refused. What the server's own limits refuse comes with no words of the API. */
function why(status: number, error: unknown): Refused {
  const said = (typeof error === "object" ? error : undefined) as { error?: string; line?: number } | undefined;
  if (said?.error === undefined && status === 413) return { message: "The file is larger than the server takes, which its max_body_bytes sets. Split the file, or raise it." };
  if (said?.error === undefined && status === 408) return { message: "The server ran out of time, which its request_timeout_seconds sets. Split the file, or raise it." };
  return { message: refusal(status, error).message, line: said?.line };
}

/** The file as it is, and not as JSON read and written again: a refusal names its line. */
const sent = ({ bytes }: Chosen) => ({ body: bytes as never, bodySerializer: () => bytes });

/** Takes the focus as it appears, in place of the step before it, which had it. */
const takeFocus = (element: HTMLElement | null) => element?.focus();

const Said = ({ className, children }: { className?: string; children: ReactNode }) => (
  <p ref={takeFocus} tabIndex={-1} className={cn("outline-none", className)}>
    {children}
  </p>
);

function Picker({ failed, onPick }: { failed?: string; onPick: (file: File) => void }) {
  const [over, setOver] = useState(false);
  const hold = (event: DragEvent, held: boolean) => {
    event.preventDefault();
    setOver(held);
  };
  return (
    <>
      <p>The file is one that Export writes, or another in its format. What it leaves out stays as it is.</p>
      <label
        onDragOver={(event) => hold(event, true)}
        onDragLeave={(event) => hold(event, false)}
        onDrop={(event) => {
          hold(event, false);
          const [file] = event.dataTransfer.files;
          if (file) onPick(file);
        }}
        className={cn(
          "relative mt-3 flex min-h-28 cursor-pointer flex-col items-center justify-center rounded-lg border border-dashed border-outline p-4 text-center hover:border-primary hover:bg-surface-hover has-focus-visible:outline-2 has-focus-visible:outline-offset-1 has-focus-visible:outline-primary",
          over && "border-primary bg-surface-hover",
        )}
      >
        <span className="font-medium text-primary">Choose a file</span>
        <span className="text-xs text-ink-muted">or drop it here</span>
        <input
          data-start
          type="file"
          accept=".json,application/json"
          className="absolute size-px opacity-0"
          onChange={(event) => {
            const file = event.target.files?.[0];
            // So that the same file, corrected, can be chosen again.
            event.target.value = "";
            if (file) onPick(file);
          }}
        />
      </label>
      <Failure message={failed} />
    </>
  );
}

/** The lines about the one at fault. A file of one line can be long, so each is cut. */
function Excerpt({ text, line }: { text: string; line: number }) {
  const from = Math.max(1, line - 2);
  const lines = text.split("\n", line + 2).slice(from - 1);
  return (
    <ol start={from} aria-label="The file there" className="mt-3 overflow-hidden rounded-md border border-line py-1 font-mono text-xs">
      {lines.map((each, at) => (
        <li
          key={from + at}
          aria-current={from + at === line || undefined}
          className="flex gap-3 px-2.5 py-0.5 text-ink-muted aria-[current]:bg-crit-soft aria-[current]:text-crit"
        >
          <span className="w-10 shrink-0 text-right tabular-nums">{from + at}</span>
          <span className="truncate whitespace-pre">{each.slice(0, 200)}</span>
        </li>
      ))}
    </ol>
  );
}

const Foot = ({ children }: { children: ReactNode }) => <div className="mt-4 flex flex-wrap items-center justify-end gap-2">{children}</div>;

export function ImportDialog({ project, csrf, onClose }: Context) {
  const queries = useQueryClient();
  const [step, setStep] = useState<Step>({ at: "pick" });
  const [making, setMaking] = useState(false);
  const [failed, setFailed] = useState<Refused>();
  const headers = { "X-IoF-CSRF": csrf };

  /** `before` is what was shown, where the project was found changed since. */
  const compare = async (file: Chosen, { notice, before }: { notice?: string; before?: Section[] } = {}) => {
    setFailed(undefined);
    let answer;
    try {
      answer = await operator(project).POST("/v1/import/preview", { headers, ...sent(file) });
    } catch {
      const made = notice === LOST ? "The import may have been made." : `Nothing was changed. ${TOO_LARGE}`;
      return setStep({ at: "refused", file, refused: { message: `No answer came back. ${made}` } });
    }
    const { data, error, response } = answer;
    if (!data) return setStep({ at: "refused", file, refused: why(response.status, error) });
    const shown = sections(data, disabledIn(file.text));
    const same = before !== undefined && JSON.stringify(shown) === JSON.stringify(before);
    setStep({ at: "shown", file, preview: data, shown, notice: same ? CHANGED_BENEATH : notice });
  };

  const pick = async (picked: File) => {
    setStep({ at: "comparing", name: picked.name });
    let bytes: ArrayBuffer;
    try {
      bytes = await picked.arrayBuffer();
    } catch {
      return setStep({ at: "pick", failed: `${picked.name} can't be read.` });
    }
    await compare({ name: picked.name, bytes: new Blob([bytes]), text: new TextDecoder().decode(bytes) });
  };

  const make = async ({ file, preview, shown }: Extract<Step, { at: "shown" }>) => {
    if (making) return;
    setMaking(true);
    setFailed(undefined);
    try {
      const { data, error, response } = await operator(project).POST("/v1/import", {
        params: { query: { expected: preview.digest } },
        headers,
        ...sent(file),
      });
      if (data) {
        setStep({ at: "done", changes: data.changes.length });
        void queries.invalidateQueries();
      } else if (response.status === 409) {
        await compare(file, { notice: CHANGED, before: shown });
      } else {
        setFailed(why(response.status, error));
      }
    } catch {
      void queries.invalidateQueries();
      await compare(file, { notice: LOST });
    }
    setMaking(false);
  };

  const another = (
    <Button variant={step.at === "refused" ? "primary" : "secondary"} disabled={making} onClick={() => setStep({ at: "pick" })}>
      Choose another file
    </Button>
  );
  const named = step.at === "comparing" ? step.name : step.at === "refused" || step.at === "shown" ? step.file.name : undefined;
  return (
    <Dialog title={named === undefined ? "Import" : `Import ${named}`} project={project} onClose={onClose} className={step.at === "shown" && step.shown.length > 0 ? "w-[min(680px,94%)]" : "w-[min(520px,90%)]"}>
      {step.at === "pick" && (
        <>
          <Picker failed={step.failed} onPick={(file) => void pick(file)} />
          <Foot>
            <Button onClick={onClose}>Cancel</Button>
          </Foot>
        </>
      )}
      {step.at === "comparing" && (
        <>
          <Said className="min-h-28 text-ink-muted">Comparing it with the project…</Said>
          <Foot>
            <Button onClick={onClose}>Cancel</Button>
          </Foot>
        </>
      )}
      {step.at === "refused" && (
        <>
          <Said>The file can't be imported.</Said>
          <Failure message={step.refused.message} />
          {step.refused.line !== undefined && <Excerpt text={step.file.text} line={step.refused.line} />}
          <Foot>
            <Button onClick={onClose}>Cancel</Button>
            {another}
          </Foot>
        </>
      )}
      {step.at === "shown" && <Shown key={step.preview.digest + (step.notice ?? "")} {...step} />}
      {step.at === "shown" && (
        <>
          <Failure message={failed?.message} />
          <Foot>
            {another}
            <span className="mr-auto" />
            {step.preview.changes.length === 0 ? (
              <Button onClick={onClose}>Close</Button>
            ) : (
              <>
                <Button onClick={onClose}>Cancel</Button>
                {/* Not disabled while it imports, which would take the focus from it. */}
                <Button variant={takesAway(step.shown) ? "danger" : "primary"} aria-busy={making} onClick={() => void make(step)}>
                  {making ? "Importing…" : "Import"}
                </Button>
              </>
            )}
          </Foot>
        </>
      )}
      {step.at === "done" && (
        <>
          <Said>
            Imported. The change log has the {step.changes === 1 ? "change" : `${count(step.changes)} changes`} in one entry.
          </Said>
          <Foot>
            <Button variant="primary" onClick={onClose}>
              Close
            </Button>
          </Foot>
        </>
      )}
    </Dialog>
  );
}

/** What the file would change. */
function Shown({ preview, shown, notice }: Extract<Step, { at: "shown" }>) {
  const already = unchanged(preview.summary);
  const nothing = preview.changes.length === 0;
  const counted = preview.changes.length === 1 ? "1 change" : `${count(preview.changes.length)} changes`;
  return (
    <>
      {notice && <Said className="mb-3 rounded-md bg-warn-soft px-3 py-2 text-warn">{notice}</Said>}
      {nothing ? <Opening taken={!notice}>The project is already as the file says, so there is nothing to import.</Opening> : <Opening taken={!notice}>The file makes {counted}, all together or none:</Opening>}
      {shown.length > 0 && (
        <ul aria-label="In short" className="mt-2 flex flex-wrap gap-1.5">
          {shown.map(({ kind, tone, brief }) => (
            <li key={kind}>
              <Badge kind={tone}>{brief}</Badge>
            </li>
          ))}
        </ul>
      )}
      {shown.length > 0 && <Sections sections={shown} />}
      {already && !nothing && <p className="mt-3 text-xs text-ink-muted">Already as the file says: {already}.</p>}
    </>
  );
}

const Opening = ({ taken, children }: { taken: boolean; children: ReactNode }) => (taken ? <Said>{children}</Said> : <p>{children}</p>);
