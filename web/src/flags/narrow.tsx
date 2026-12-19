/** Narrowing the limits of the flags chosen in the flag list, in one change (IOF-371 to
 * IOF-373): each may then run only where both its limits and those given allow. What it does
 * to each flag and its devices is shown before it is made. */
import { useQuery } from "@tanstack/react-query";
import { useState } from "react";

import { answered, operator } from "../api/client.ts";
import type { components } from "../api/schema";
import { ChangeDialog, PREVIEW, type Context } from "../components/dialog.tsx";
import { useSettled } from "../lib/settled.ts";
import { LimitsFields } from "./limits-fields.tsx";
import { limited, limitsOf, limitWords, type Draft, type Limits } from "./limits.ts";
import { does } from "./reach.ts";

type Narrowed = components["schemas"]["Narrowed"];

/** A flag's limits in words, or that it has none. */
export function limitsWords({ firmware = [], hardware = [] }: Limits): string {
  const parts = [
    firmware.length > 0 && `firmware ${firmware.map(limitWords).join(", ")}`,
    hardware.length > 0 && `hardware ${hardware.join(", ")}`,
  ].filter(Boolean);
  return parts.length > 0 ? parts.join("; ") : "no limits";
}

/** What narrowing `names` by `limits` does, read once the limits rest. */
function useNarrowing(names: string[], limits: Limits | undefined, { project, csrf }: Context) {
  return useQuery({
    gcTime: 0,
    refetchInterval: false,
    refetchOnWindowFocus: false,
    queryKey: [PREVIEW, project, "narrowing", names, limits],
    enabled: limits !== undefined,
    queryFn: () =>
      answered(
        operator(project).POST("/v1/flag-limits/narrowing/preview", {
          headers: { "X-IoF-CSRF": csrf },
          body: { flags: { names }, limits: limits! },
        }),
      ),
  });
}

/** Each flag the narrowing changes, with its limits after and what that does to devices. */
function Outcome({ narrowed }: { narrowed: Narrowed }) {
  return (
    <ul aria-label="What it does to each flag" className="mt-2 max-h-56 overflow-y-auto text-xs">
      {narrowed.flags.map(({ flag, before, after, effect }) => (
        <li key={flag} className="mb-1.5 break-words">
          <span className="font-mono font-semibold">{flag}</span>:{" "}
          {limitsWords(before) === limitsWords(after) ? (
            <>keeps {limitsWords(after)}.</>
          ) : (
            <>
              {limitsWords(before)} becomes {limitsWords(after)}.
            </>
          )}{" "}
          <span className="text-ink-muted">{does({ reach: "all_devices", effect })}</span>
        </li>
      ))}
    </ul>
  );
}

export function NarrowLimits(props: Context & { names: string[]; onDone: () => void }) {
  const { names, project, csrf, onClose, onDone } = props;
  const [drafts, setDrafts] = useState<Draft[]>([]);
  const [hardware, setHardware] = useState<string[]>([]);
  const limits = limitsOf(drafts, hardware);
  const given = limits !== undefined && limited(limits);
  const typed = JSON.stringify(given ? limits : null);
  const settled = useSettled(typed);
  const rests = given && typed === settled;
  const narrowing = useNarrowing(names, rests ? limits : undefined, props);
  const count = names.length === 1 ? "1 flag" : `${names.length} flags`;
  return (
    <ChangeDialog
      title={`Narrow the limits of ${count}`}
      project={project}
      onClose={onClose}
      onDone={onDone}
      className="w-[min(600px,94%)]"
      label="Narrow"
      danger
      ready={rests && narrowing.isSuccess}
      refused={rests ? narrowing.error?.message : undefined}
      change={() =>
        operator(project).POST("/v1/flag-limits/narrowing", {
          headers: { "X-IoF-CSRF": csrf },
          body: { flags: { names }, limits: limits! },
        })
      }
    >
      <p className="mb-3 text-ink-muted">
        Each flag keeps its own limits and is also held to these: it runs only on firmware and hardware both allow, and is off on
        every other device. No flag is let run anywhere new, and flags created later are not changed.
      </p>
      <LimitsFields
        legend="Limits to narrow them by"
        narrowing
        drafts={drafts}
        hardware={hardware}
        onDrafts={setDrafts}
        onHardware={setHardware}
      />
      <div className="mt-2 min-h-5" aria-live="polite">
        {rests && narrowing.data && <Outcome narrowed={narrowing.data} />}
      </div>
    </ChangeDialog>
  );
}
