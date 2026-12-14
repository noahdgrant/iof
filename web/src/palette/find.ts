/** What the palette finds on the server. An area says in its own `find.ts` how it searches its
 * things, and is added to the list in `finds.ts`. */
import type { Session } from "../api/client.ts";

/** A page to go to. The project is added to its search. */
export interface Place {
  to: string;
  params?: Record<string, string>;
  search?: Record<string, string | undefined>;
}

export interface Found {
  name: string;
  /** A word or two on it, such as its state. */
  detail?: string;
  place: Place;
}

/** How many of each kind the palette shows, and asks the server for. */
export const FEW = 5;

export interface Find {
  /** What it finds, as its heading says it: "Flags". */
  kind: string;
  /** Whether the server lets the person search them. */
  shown: (session: Session) => boolean;
  /** The first `FEW` that fit what is typed, and how many do. */
  read: (project: string | undefined, typed: string) => Promise<{ found: Found[]; total: number }>;
  /** The list of all that fit. */
  list: (typed: string) => Place;
}
