/** What the flag list and a flag's page both show of a flag. */
import { useQuery, useQueryClient } from "@tanstack/react-query";

import { answered, operator } from "../api/client.ts";
import { ChangeButton } from "../components/change-button.tsx";
import { cn } from "../lib/cn.ts";
import { count } from "../lib/count.ts";
import { flagQuery } from "./editing.tsx";
import { healthWords } from "./health.ts";

const readStatus = (name: string, project: string | undefined) =>
  answered(operator(project).GET("/v1/flags/{name}/status", { params: { path: { name } } }));

/** A flag's state across its devices, and `of`, the flag as it was before they were counted.
 * Counts that started after a change of its rules are the ones that say what it did. */
export function useStatus(name: string, project: string | undefined, options: { enabled?: boolean } = {}) {
  const queries = useQueryClient();
  return useQuery({
    queryKey: ["status", project, name],
    ...options,
    queryFn: async () => {
      // The page reads the flag at the same times, and this joins that read. Where it fails
      // the counts stand, of rules nobody knows.
      const of = await queries.fetchQuery(flagQuery(name, project)).catch(() => undefined);
      return { counts: await readStatus(name, project), of };
    },
  });
}

export type DeviceCounts = Awaited<ReturnType<typeof readStatus>>;

/** The parts of a flag's bar, in the order they are drawn and said. */
export const healthParts = (data: DeviceCounts | undefined) => [
  { devices: data?.confirmed ?? 0, words: "confirmed", label: "Confirmed", colour: "bg-state-confirmed" },
  { devices: data?.on_trial ?? 0, words: "on trial", label: "On trial", colour: "bg-state-trial" },
  { devices: data?.not_yet_reported ?? 0, words: "not yet reported", label: "Not yet reported", colour: "bg-state-waiting" },
  { devices: data?.reverted.devices ?? 0, words: "reverted", label: "Reverted", colour: "bg-state-reverted" },
];

export function HealthBar({ data, failed = false, big = false }: { data: DeviceCounts | undefined; failed?: boolean; big?: boolean }) {
  const parts = healthParts(data).filter((part) => part.devices > 0);
  const none = data ? "On no devices" : failed ? "Devices not counted" : "Counting devices";
  const said = parts.map((part) => `${count(part.devices)} ${part.words}`).join(", ") || none;
  return (
    <span role="img" aria-label={said} title={said} className={cn("flex gap-px overflow-hidden bg-surface-muted", big ? "h-3.5 rounded" : "h-2 rounded-sm")}>
      {parts.map((part) => (
        <i key={part.words} className={`block min-w-[3px] ${part.colour}`} style={{ flex: `${part.devices} 0 0` }} />
      ))}
    </span>
  );
}

/** The devices of a flag, as one bar and the numbers that matter most. `failed` says that
 * they could not be counted. */
export const Health = ({ data, failed }: { data: DeviceCounts | undefined; failed: boolean }) => (
  <>
    <HealthBar data={data} failed={failed} />
    <span className="block truncate text-xs text-ink-muted" title={data ? healthWords(data) : undefined}>
      {data ? healthWords(data) : failed ? "Not counted" : "…"}
    </span>
  </>
);

/** How the mockup's switch looks, which `aria-checked` turns on. */
export const SWITCH =
  "relative block h-5 w-[34px] shrink-0 cursor-pointer rounded-full bg-state-waiting aria-checked:bg-state-confirmed disabled:cursor-default disabled:opacity-40";

export const Knob = ({ on }: { on: boolean }) => (
  <span className={cn("absolute top-[3px] size-3.5 rounded-full bg-white transition-[left]", on ? "left-[17px]" : "left-[3px]")} />
);

/** The switch of the mockup: a press asks for the other side, which is then confirmed. The
 * palette calls that `offer`, of what the switch is for. */
export function Toggle(props: { on: boolean; label: string; offer: string; of: string; disabled?: boolean; onClick: () => void }) {
  const { on, label, offer, of, disabled, onClick } = props;
  return (
    <ChangeButton
      plain
      offer={offer}
      of={of}
      role="switch"
      aria-checked={on}
      aria-label={label}
      disabled={disabled}
      onClick={onClick}
      className={SWITCH}
    >
      <Knob on={on} />
    </ChangeButton>
  );
}
