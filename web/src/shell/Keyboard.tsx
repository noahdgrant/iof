/** The keys that work on every page, and what they open (design/ui.md, "The keyboard"). */
import { useRouter } from "@tanstack/react-router";
import { useEffect } from "react";

import type { Session } from "../api/client.ts";
import { Dialog } from "../components/dialog.tsx";
import { Kbd } from "../components/kbd.tsx";
import { Button } from "../components/ui/button.tsx";
import { Palette } from "../palette/Palette.tsx";
import { goBack, leaveSearch, toRow, toSearch } from "../lib/moving.ts";
import type { RailPage } from "./rail.ts";
import { actionOf, isMac, SHORTCUTS, singleKeys, type Action } from "./shortcuts.ts";

/** What is open over the page. */
export type Open = "palette" | "shortcuts";

/** Where a key is typed, or does what the field or menu it is in does with it. */
const TAKES_KEYS = "input, textarea, select, [contenteditable], [role=menu]";

export const paletteKeys = () => (isMac() ? "⌘ K" : "Ctrl K");

export function Keyboard(props: { session: Session; places: RailPage[]; open: Open | undefined; setOpen: (open: Open | undefined) => void }) {
  const { session, places, open, setOpen } = props;
  const { history } = useRouter();
  useEffect(() => {
    const does: Record<Action, () => boolean> = {
      // Over another dialog or a menu it opens nothing: that one is answered first.
      palette: () => {
        if (open === "palette") setOpen(undefined);
        else if (!document.querySelector("dialog[open], [role=menu]")) setOpen("palette");
        // Or the browser would take the key.
        return true;
      },
      shortcuts: () => {
        setOpen("shortcuts");
        return true;
      },
      search: toSearch,
      next: () => toRow(1),
      previous: () => toRow(-1),
      back: () => goBack(history),
    };
    const press = (event: KeyboardEvent) => {
      if (event.defaultPrevented || event.isComposing) return;
      const single = singleKeys();
      const within = event.target instanceof Element && event.target.closest(TAKES_KEYS) !== null;
      const busy = within || document.querySelector("dialog[open]") !== null;
      const action = actionOf(event, { mac: isMac(), busy, single });
      // A key held down repeats, which is for moving from row to row: an Escape that closed a
      // dialog would go on to leave the page.
      if (event.repeat && action !== "next" && action !== "previous") {
        if (action === "palette") event.preventDefault();
        return;
      }
      const done = action ? does[action]() : single && event.key === "Escape" && leaveSearch();
      if (done) event.preventDefault();
    };
    document.addEventListener("keydown", press);
    return () => document.removeEventListener("keydown", press);
  }, [history, open, setOpen]);

  const onClose = () => setOpen(undefined);
  return (
    <>
      {open === "palette" && <Palette session={session} places={places} onClose={onClose} />}
      {open === "shortcuts" && <Shortcuts onClose={onClose} />}
    </>
  );
}

function Shortcuts({ onClose }: { onClose: () => void }) {
  const single = singleKeys();
  const keys = [{ key: paletteKeys(), does: "Find anything, or change what the page shows" }, ...SHORTCUTS];
  return (
    <Dialog title="Keyboard shortcuts" onClose={onClose}>
      <dl>
        {keys.map(({ key, does }) => (
          <div key={key} className="flex min-h-9 items-center gap-3 border-t border-line py-1.5">
            <dt className="order-last">
              <Kbd>{key}</Kbd>
            </dt>
            <dd className="mr-auto">{does}</dd>
          </div>
        ))}
      </dl>
      <p className="mt-2 text-xs text-ink-muted">
        {single
          ? `Those of a single key can be turned off in the menu under your name.`
          : `Only ${paletteKeys()} works: those of a single key are turned off in the menu under your name.`}
      </p>
      <div className="mt-4 flex justify-end">
        <Button data-start onClick={onClose}>
          Close
        </Button>
      </div>
    </Dialog>
  );
}
