import { useEffect, useState } from "react";

/** How long typing rests before it is acted on. */
const TYPING_PAUSE_MS = 250;

/** The text of a box whose `value` is held elsewhere, as by the URL. Once typing rests,
 * `onRest` hears what is in the box, trimmed, or nothing where it is empty. */
export function useTyped(value: string | undefined, onRest: (value: string | undefined) => void) {
  const [typed, setTyped] = useState(value ?? "");
  // The value can change under the box, as when the person goes back.
  const [held, setHeld] = useState(value);
  if (held !== value) {
    setHeld(value);
    if ((value ?? "") !== typed.trim()) setTyped(value ?? "");
  }
  useEffect(() => {
    const given = typed.trim() || undefined;
    if (given === value) return;
    const pause = setTimeout(() => onRest(given), TYPING_PAUSE_MS);
    return () => clearTimeout(pause);
    // Only typing is acted on: a change of the value is not.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [typed]);
  return [typed, setTyped] as const;
}
