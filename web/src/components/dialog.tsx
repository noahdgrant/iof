/** Dialogs. Each change is shown before it is made, and made on its own (design/ui.md,
 * "Changes and confirmation"). */
import { useQueryClient, type QueryClient } from "@tanstack/react-query";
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
 * with `data-start`. A `light` one asks nothing: its title is read out and not shown, and a
 * press outside closes it. While it is `held`, Escape does not close it. */
export function Dialog(props: {
  held?: boolean;
  title: string;
  project?: string;
  light?: boolean;
  onClose: () => void;
  className?: string;
  children: ReactNode;
}) {
  const { held = false, title, project, light = false, onClose, className, children } = props;
  const dialog = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    const before = document.activeElement;
    const table = before?.closest<HTMLElement>("[role=region][tabindex]");
    dialog.current?.showModal();
    // React's autoFocus runs before the dialog shows, so the start is chosen here.
    dialog.current?.querySelector<HTMLElement>("[data-start]")?.focus();
    // A dialog taken off the page leaves the focus nowhere, so it goes back to where it was.
    // The change may have removed that, as it does the row of what it deleted: then to the
    // table the row was in, or to the page's heading.
    return () => {
      if (before === document.body) return;
      const places = [before, table, document.querySelector("h1")];
      const place = places.find((each) => each instanceof HTMLElement && each.isConnected);
      (place as HTMLElement | undefined)?.focus();
    };
  }, []);
  return (
    <dialog
      ref={dialog}
      aria-label={title}
      onClose={onClose}
      // A browser lets a page refuse `cancel` once only, so the key is refused too.
      onKeyDown={(event) => held && event.key === "Escape" && event.preventDefault()}
      // Escape closes it here and now. The browser would close it first and say so later, and
      // a key pressed between the two would find it open and not on the page.
      onCancel={(event) => {
        // A file box in it has a `cancel` of its own, which comes up to here.
        if (event.target !== event.currentTarget) return;
        event.preventDefault();
        if (!held) onClose();
      }}
      // What is in it covers it whole, so a press on the dialog itself is one outside. Not a
      // click, which a press in it let go of outside makes too.
      onMouseDown={(event) => {
        if (!light || event.target !== event.currentTarget) return;
        // Or the press would take the focus from where closing gives it back.
        event.preventDefault();
        onClose();
      }}
      className={cn("m-auto w-[min(460px,90%)] rounded-[10px] bg-surface p-[22px] text-ink shadow-2xl", className)}
    >
      <h2 hidden={light} className="mb-2 text-[17px] font-semibold break-words">
        {title}
      </h2>
      {project !== undefined && <p className="mb-2 text-xs text-ink-muted">In the project {project}</p>}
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
export type Call<Data = unknown> = () => Promise<{ data?: Data; error?: unknown; response: Response }>;

/** Starts the key of what a dialog reads of the change it is about to make. */
export const PREVIEW = "preview";

/** Thrown by a change that asked the server for nothing, with why in words for the person. */
export class NotSent extends Error {}

const LOST = "No answer came back, so the change may have been made. Check before you try again.";

/** Reads every page again after a change, and waits for it but for what takes the server long,
 * which a query says in its `meta`. The dialog's own preview is not read again: a change made
 * once may be refused a second time. */
async function readAgain(queries: QueryClient) {
  void queries.invalidateQueries({ predicate: ({ meta }) => Boolean(meta?.slow) });
  await queries.invalidateQueries({ predicate: ({ meta, queryKey }) => !meta?.slow && queryKey[0] !== PREVIEW });
}

/** Makes a change, keeping the refusal, the API's own words, if there is one. Once it is
 * made, every page is read again and then `onDone` has what it answered. `goTo` comes
 * before the reading, and `onSecret` in place of waiting for it (see `ChangeDialog`). */
export function useMake<Data = unknown>(
  onDone: (data: Data) => void,
  { goTo, onSecret }: { goTo?: (data: Data) => Promise<void>; onSecret?: (data: Data) => void } = {},
) {
  const queries = useQueryClient();
  const [failed, setFailed] = useState<string>();
  // From the press until `onDone` has run, so that a second press cannot make it twice.
  const [busy, setBusy] = useState(false);
  const fail = (message: string) => {
    setFailed(message);
    setBusy(false);
  };
  const make = async (call: Call<Data>) => {
    setBusy(true);
    setFailed(undefined);
    let answer: Awaited<ReturnType<Call<Data>>>;
    try {
      answer = await call();
    } catch (reason) {
      if (reason instanceof NotSent) return fail(reason.message);
      fail(LOST);
      // So that the page says whether it was made.
      return void queries.invalidateQueries();
    }
    const { data, error, response } = answer;
    if (!response.ok) return fail(refusal(response.status, error).message);
    if (onSecret) {
      onSecret(data as Data);
      return void queries.invalidateQueries();
    }
    await goTo?.(data as Data);
    await readAgain(queries);
    onDone(data as Data);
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
export function ChangeDialog<Data = unknown>(props: {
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
  change: Call<Data>;
  /** Hears what the change answered, once every page is read again, and closes the dialog
   * or shows something else in its place. `onClose` if left out. */
  onDone?: (data: Data) => void;
  /** For a change that answers a key or secret nothing shows again: hears it at once, in
   * place of `onDone`, so that no page read again, or failing to be, can lose it. */
  onSecret?: (data: Data) => void;
  /** What saving replaces, as last read. Where it changes while the dialog is open, the
   * dialog says so: it started from what was there before. */
  replaces?: unknown;
  /** Starts the dialog again from what is there now. Where it is given, a change to what
   * saving replaces holds the button until the person does. */
  onReload?: () => void;
  /** Goes to another page before any page is read again: away from one whose subject the
   * change removed, or to the one of what it made. */
  goTo?: (data: Data) => Promise<void>;
  /** Another thing to do with what the dialog changes, such as deleting it, at the left of
   * the buttons. */
  aside?: ReactNode;
  children: ReactNode;
}) {
  const {
    title,
    project,
    onClose,
    className,
    label,
    danger = false,
    ready: filled = true,
    refused,
    change,
    onDone = onClose,
    onSecret,
    replaces,
    onReload,
    goTo,
    aside,
    children,
  } = props;
  const making = useMake<Data>(onDone, { goTo, onSecret });
  const [started] = useState(() => JSON.stringify(replaces));
  // Its own change is read again too, before the dialog closes.
  const overtaken = !making.busy && JSON.stringify(replaces) !== started;
  const ready = filled && !(overtaken && onReload);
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
        {overtaken && (
          <div role="status" className="mt-2 flex flex-wrap items-center gap-2.5 text-warn">
            <p className="mr-auto">
              This has changed since you opened it. Saving can undo that change. {onReload ? "Reload to start from it." : "Cancel to see it first."}
            </p>
            {onReload && <Button onClick={onReload}>Reload</Button>}
          </div>
        )}
        {/* While the change is made and read again, what is there may already hold it. */}
        <Failure message={making.failed ?? (making.busy ? undefined : refused)} />
        <div className="mt-4 flex justify-end gap-2">
          {aside && <div className="mr-auto">{aside}</div>}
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
