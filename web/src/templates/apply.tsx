/** Applying a saved template change that only turns flags off to the open flags made from the
 * template (IOF-392): each setting set off, with the flags that have their own setting for its
 * target left as they are, and narrower limits. What it does to each flag and how many devices
 * it turns off are shown before anyone confirms. */
import { useQueries, useQuery } from "@tanstack/react-query";
import { useEffect } from "react";

import { answered, ApiError, operator } from "../api/client.ts";
import type { components } from "../api/schema";
import { ChangeDialog, PREVIEW, type Call, type Context } from "../components/dialog.tsx";
import { limitsWords } from "../flags/narrow.tsx";
import { count, devicesWord } from "../lib/count.ts";
import type { OffOnly } from "./template.ts";

type FlagsSet = components["schemas"]["FlagsSet"];
type Narrowed = components["schemas"]["Narrowed"];
type Effect = components["schemas"]["FlagEffect"];

/** A preview, or `null` where it chooses no flag: no open flag is made from the template. */
async function orNone<T>(call: Promise<{ data?: T; error?: unknown; response: Response }>): Promise<T | null> {
  try {
    return await answered(call);
  } catch (reason) {
    if (reason instanceof ApiError && reason.status === 404) return null;
    throw reason;
  }
}

/** The target of a setting in words: all devices, or a group. */
const targetWords = (group: string | null) => (group === null ? "all devices" : `the group ${group}`);

const flagsWord = (flags: number) => `${count(flags)} ${flags === 1 ? "flag" : "flags"}`;

/** What applying the change does to devices, summed over the flags it changes. */
function turnsOff(effects: (Effect | undefined)[], flags: number): string {
  if (effects.some((effect) => effect === undefined)) return "How many devices it turns them off for is shown to those who may read devices.";
  const off = effects.reduce((sum, effect) => sum + (effect?.turns_off ?? 0), 0);
  if (off === 0) return "No device changes at its next check-in.";
  const each = flags === 1 ? "" : ", counting a device once for each flag";
  return `Turns ${flags === 1 ? "it" : "them"} off for ${count(off)} ${devicesWord(off)} at their next check-in${each}, and on for none.`;
}

export function ApplyTemplate(props: Context & { template: string; offer: OffOnly }) {
  const { template, offer, project, csrf, onClose } = props;
  const headers = { "X-IoF-CSRF": csrf };
  const flags = { template, state: "active" as const };
  const setting = (group: string | null) => ({ flags, value: "off", skip_set: true, ...(group === null ? {} : { group }) });
  const fixed = { gcTime: 0, refetchInterval: false, refetchOnWindowFocus: false } as const;
  const settings = useQueries({
    queries: offer.offs.map((group) => ({
      ...fixed,
      queryKey: [PREVIEW, project, "apply", template, group],
      queryFn: () => orNone<FlagsSet>(operator(project).POST("/v1/flag-settings/preview", { headers, body: setting(group) })),
    })),
  });
  const limits = offer.limits;
  const narrowing = useQuery({
    ...fixed,
    queryKey: [PREVIEW, project, "apply", template, "limits", limits],
    enabled: limits !== undefined,
    queryFn: () => orNone<Narrowed>(operator(project).POST("/v1/flag-limits/narrowing/preview", { headers, body: { flags, limits: limits! } })),
  });
  const asked = [...settings, ...(limits ? [narrowing] : [])];
  const failed = asked.find((query) => query.error)?.error;
  const loaded = asked.every((query) => query.isSuccess);

  // Each target with the flags it sets, and the flags whose limits it narrows.
  const set = offer.offs.map((group, at) => ({ group, answer: settings[at]?.data ?? null }));
  const narrowed = (narrowing.data?.flags ?? []).filter(({ before, after }) => limitsWords(before) !== limitsWords(after));
  const changes = [...set.flatMap(({ answer }) => answer?.flags ?? []), ...narrowed];
  const changed = new Set(changes.map(({ flag }) => flag));
  const turnsOn = changes.some(({ effect }) => (effect?.turns_on ?? 0) > 0);
  const nothing = loaded && changes.length === 0 && set.every(({ answer }) => (answer?.skipped.length ?? 0) === 0);
  // An offer with nothing to apply is not made.
  useEffect(() => {
    if (nothing) onClose();
  }, [nothing, onClose]);
  if (nothing) return null;

  const change: Call = async () => {
    let last: Awaited<ReturnType<Call>> | undefined;
    for (const { group, answer } of set) {
      if (!answer || answer.flags.length === 0) continue;
      last = await operator(project).POST("/v1/flag-settings", { headers, body: setting(group) });
      if (!last.response.ok) return last;
    }
    if (limits && narrowed.length > 0) last = await operator(project).POST("/v1/flag-limits/narrowing", { headers, body: { flags, limits } });
    return last!;
  };
  return (
    <ChangeDialog
      title={`Apply to the flags made from ${template}`}
      project={project}
      onClose={onClose}
      className="w-[min(600px,94%)]"
      label="Apply"
      danger
      ready={loaded && changed.size > 0 && !turnsOn}
      refused={failed?.message ?? (turnsOn ? "It would turn devices on, so change those flags one at a time." : undefined)}
      change={change}
    >
      <p className="mb-3 text-ink-muted">
        The template's change only turns flags off. Flags already made from it keep what it gave them unless it is applied to them too: to each open flag made
        from it, now.
      </p>
      {!loaded && !failed && <p>Counting what it does…</p>}
      {loaded && (
        <>
          <ul aria-label="What it does" className="mb-3 flex flex-col gap-1.5">
            {set.map(({ group, answer }) => (
              <li key={group ?? ""} className="break-words">
                {answer && answer.flags.length > 0 ? (
                  <>
                    Sets {targetWords(group)} off on {flagsWord(answer.flags.length)}: {answer.flags.map(({ flag }) => flag).join(", ")}.
                  </>
                ) : (
                  <>Sets {targetWords(group)} off on no flag.</>
                )}
                {answer?.skipped.map(({ flag, setting: own }) => (
                  <span key={flag} className="block text-ink-muted">
                    Skips {flag}: it has its own setting for {targetWords(group)}, {own}.
                  </span>
                ))}
              </li>
            ))}
            {limits && (
              <li className="break-words">
                {narrowed.length > 0 ? (
                  <>
                    Narrows the limits of {flagsWord(narrowed.length)} by {limitsWords(limits)}: {narrowed.map(({ flag }) => flag).join(", ")}.
                  </>
                ) : (
                  <>Narrows the limits of no flag: each already runs only where {limitsWords(limits)} allows.</>
                )}
              </li>
            )}
          </ul>
          <p aria-live="polite">
            Changes {flagsWord(changed.size)}.{" "}
            {turnsOff(
              changes.map(({ effect }) => effect),
              changed.size,
            )}
          </p>
        </>
      )}
    </ChangeDialog>
  );
}
