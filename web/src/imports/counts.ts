/** The devices an import turns each flag on and off for. The server reads the whole fleet to
 * count them, so they come after the changes, which never wait for them. */
import { useEffect, useRef, useState } from "react";

import { operator, refusal } from "../api/client.ts";
import type { Reach } from "./changes.ts";

/** A dry run that is shown, and the file it is of. */
export interface Dry {
  digest: string;
  bytes: Blob;
}

export interface Counts {
  reach?: Reach;
  /** Why they could not be counted. */
  failed?: string;
  again: () => void;
}

function why(status: number, error: unknown): string {
  if (typeof (error as { error?: unknown } | undefined)?.error === "string") return refusal(status, error).message;
  if (status === 408) return "The server ran out of time, which its request_timeout_seconds sets.";
  return `No answer came back from the server, only a ${status} on the way to it.`;
}

/** Counts for `dry`, or nothing while there is none. `onChanged` is called when the project is
 * no longer the one the dry run was of. The count of a dry run no longer shown is given up,
 * which stops the server counting. */
export function useCounts(dry: Dry | undefined, { project, csrf, onChanged }: { project: string | undefined; csrf: string; onChanged: () => void }): Counts {
  const [attempt, setAttempt] = useState(0);
  const [found, setFound] = useState<{ of: Dry; reach?: Reach; failed?: string }>();
  const changed = useRef(onChanged);
  useEffect(() => {
    changed.current = onChanged;
  });
  useEffect(() => {
    if (!dry) return;
    const given = new AbortController();
    const count = async () => {
      let answer;
      try {
        answer = await operator(project).POST("/v1/import/preview/counts", {
          params: { query: { expected: dry.digest } },
          headers: { "X-IoF-CSRF": csrf },
          // As the dry run was sent it.
          body: dry.bytes as never,
          bodySerializer: () => dry.bytes,
          signal: given.signal,
        });
      } catch {
        if (!given.signal.aborted) setFound({ of: dry, failed: "No answer came back." });
        return;
      }
      if (given.signal.aborted) return;
      const { data, error, response } = answer;
      if (data) setFound({ of: dry, reach: new Map(data.flags.map(({ flag, effect }) => [flag, effect])) });
      else if (response.status === 409) {
        setFound({ of: dry, failed: "The project changed meanwhile." });
        changed.current();
      } else setFound({ of: dry, failed: why(response.status, error) });
    };
    void count();
    return () => given.abort();
  }, [dry, project, csrf, attempt]);
  const again = () => {
    setFound(undefined);
    setAttempt((before) => before + 1);
  };
  return found && found.of === dry ? { ...found, again } : { again };
}
