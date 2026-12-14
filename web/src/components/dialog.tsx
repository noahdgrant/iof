/** Dialogs. Each change is shown before it is made, and made on its own (design/ui.md,
 * "Changes and confirmation"). */
import { useQueryClient } from "@tanstack/react-query";
import { useEffect, useRef, useState, type KeyboardEvent, type ReactNode } from "react";

import { refusal } from "../api/client.ts";
import { cn } from "../lib/cn.ts";
import { Button } from "./ui/button.tsx";

/** What a dialog that changes something is given besides the change. */
export interface Context {
  project: string | undefined;
  csrf: string;
  onClose: () => void;
}

/** A dialog, open for as long as it is rendered. The focus starts on the first element in it
 * with `data-start`. */
export function Dialog(props: { title: string; project?: string; onClose: () => void; className?: string; children: ReactNode }) {
  const { title, project, onClose, className, children } = props;
  const dialog = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    dialog.current?.showModal();
    // React's autoFocus runs before the dialog shows, so the start is chosen here.
    dialog.current?.querySelector<HTMLElement>("[data-start]")?.focus();
  }, []);
  return (
    <dialog
      ref={dialog}
      aria-label={title}
      onClose={onClose}
      className={cn("m-auto w-[min(460px,90%)] rounded-[10px] bg-surface p-[22px] text-ink shadow-2xl", className)}
    >
      <h2 className="mb-2 text-[17px] font-semibold break-words">{title}</h2>
      {project !== undefined && project !== "default" && <p className="mb-2 text-xs text-ink-muted">In the project {project}</p>}
      {children}
    </dialog>
  );
}

export const Failure = ({ message }: { message: string | undefined }) =>
  message ? (
    <p role="alert" className="mt-2 text-crit">
      {message}
    </p>
  ) : null;

/** A call that changes something, as `operator(project)` answers it. */
export type Call = () => Promise<{ error?: unknown; response: Response }>;

/** Makes a change, keeping the refusal, the API's own words, if there is one. */
export function useMake(onDone: () => void | Promise<void>, { leaves = false }: { leaves?: boolean } = {}) {
  const queries = useQueryClient();
  const [failed, setFailed] = useState<string>();
  const [busy, setBusy] = useState(false);
  const make = async (call: Call) => {
    setBusy(true);
    const { error, response } = await call();
    setBusy(false);
    if (!response.ok) return setFailed(refusal(response.status, error).message);
    // A page about what is now gone is left before anything is read again.
    if (leaves) await onDone();
    await queries.invalidateQueries();
    if (!leaves) await onDone();
  };
  return { make, busy, failed };
}

/** Where a change takes something away, Enter in a field leads to Cancel, not to the change. */
const toCancel = (event: KeyboardEvent<HTMLFormElement>) => {
  if (event.key !== "Enter" || !(event.target instanceof HTMLInputElement)) return;
  event.preventDefault();
  event.currentTarget.querySelector<HTMLElement>("[data-cancel]")?.focus();
};

/** The dialog of one change: what it does, any fields it takes, and the button that makes
 * it. A refusal is shown in it. The focus starts in the first field with `data-start`, or
 * else on the button, or on Cancel where the change takes something away. */
export function ChangeDialog(props: {
  title: string;
  project: string | undefined;
  onClose: () => void;
  className?: string;
  /** The words on the button that makes the change. */
  label: string;
  /** Whether the change turns something off or removes it. */
  danger?: boolean;
  /** Whether the change can be made as it stands. */
  ready?: boolean;
  /** Why the change would be refused, where that is known before it is made. */
  refused?: string;
  change: Call;
  /** Where to go from a page whose subject the change removes, in place of `onClose`. */
  leave?: () => Promise<void>;
  children: ReactNode;
}) {
  const { title, project, onClose, className, label, danger = false, ready = true, refused, change, leave, children } = props;
  const making = useMake(leave ?? onClose, { leaves: leave !== undefined });
  return (
    <Dialog title={title} project={project} onClose={onClose} className={className}>
      <form
        onKeyDown={danger ? toCancel : undefined}
        onSubmit={(event) => {
          event.preventDefault();
          if (ready && !making.busy) void making.make(change);
        }}
      >
        {children}
        <Failure message={making.failed ?? refused} />
        <div className="mt-4 flex justify-end gap-2">
          <Button data-cancel data-start={danger || undefined} onClick={onClose}>
            Cancel
          </Button>
          <Button type="submit" data-start={danger ? undefined : true} variant={danger ? "danger" : "primary"} disabled={!ready || making.busy}>
            {label}
          </Button>
        </div>
      </form>
    </Dialog>
  );
}
