/** The changes the page shown offers the palette. A control that asks for a change offers it
 * here for as long as it is on the page (components/change-button.tsx, and the menu of a
 * row), so the palette names no area's changes, offers what the page offers and no more, and
 * opens the same confirmation. */
import { useEffect, useId, useSyncExternalStore, type RefObject } from "react";

export interface Offer {
  /** What it does: "Turn on for all devices". */
  label: string;
  /** What it does it to, where the page has many alike, such as a row's name. It is then
   * offered once a word of what it does is typed. */
  of?: string;
  /** Asks for the change. A press of the control if left out. */
  run?: () => void;
}

interface Control {
  at: RefObject<HTMLElement | null>;
  offers: Offer[];
}

const controls = new Map<string, Control>();
/** The palette, while it is open. */
const listeners = new Set<() => void>();
let version = 0;

const changed = () => {
  version += 1;
  listeners.forEach((listener) => listener());
};

const subscribe = (listener: () => void) => {
  listeners.add(listener);
  return () => void listeners.delete(listener);
};

/** Offers what the control `at` does. */
export function useOffers(at: RefObject<HTMLElement | null>, offers: Offer[]) {
  const id = useId();
  // At each render: a control comes to do something else, as Disable becomes Enable.
  useEffect(() => {
    controls.set(id, { at, offers });
    changed();
  });
  useEffect(
    () => () => {
      controls.delete(id);
      changed();
    },
    [id],
  );
}

const before = (a: Element, b: Element) => (a.compareDocumentPosition(b) & Node.DOCUMENT_POSITION_FOLLOWING ? -1 : 1);

/** Everything the page offers now, in the order of its controls. */
function offered(): (Offer & { id: string; run: () => void })[] {
  return [...controls.entries()]
    .flatMap(([id, { at, offers }]) => {
      const control = at.current;
      return control === null || control.matches(":disabled") ? [] : [{ id, control, offers }];
    })
    .sort((a, b) => before(a.control, b.control))
    .flatMap(({ id, control, offers }) =>
      offers.map((offer) => ({
        ...offer,
        id: `${id} ${offer.label}`,
        run: () => {
          // So that the confirmation gives the focus back to the control that makes the change.
          control.focus();
          (offer.run ?? (() => control.click()))();
        },
      })),
    );
}

/** What the page offers, kept up to date as the page changes. */
export function useOffered() {
  useSyncExternalStore(subscribe, () => version);
  return offered();
}
