import { useEffect, useState } from "react";

const TYPING_PAUSE_MS = 250;

/** What is typed, once typing rests, so that the server is not asked at every key. */
export function useSettled(typed: string): string {
  const [settled, setSettled] = useState(typed);
  useEffect(() => {
    const pause = setTimeout(() => setSettled(typed), TYPING_PAUSE_MS);
    return () => clearTimeout(pause);
  }, [typed]);
  return settled;
}
