/** What the flag list and a flag's page both show of a flag. */
import { useQuery } from "@tanstack/react-query";

import { answered, operator } from "../api/client.ts";
import { Ago } from "../components/ago.tsx";
import { ChangeButton } from "../components/change-button.tsx";
import { cn } from "../lib/cn.ts";
import { count, devicesWord } from "../lib/count.ts";

export const readStatus = (name: string, project: string | undefined) =>
  answered(operator(project).GET("/v1/flags/{name}/status", { params: { path: { name } } }));

/** A flag's state across its devices. */
export function useStatus(name: string, project: string | undefined, options: { enabled?: boolean; refetchInterval?: false } = {}) {
  return useQuery({
    queryKey: ["status", project, name],
    ...options,
    queryFn: () => readStatus(name, project),
  });
}

export type DeviceCounts = NonNullable<ReturnType<typeof useStatus>["data"]>;

/** The parts of a flag's bar, in the order they are drawn and said. */
export const healthParts = (data: DeviceCounts | undefined) => [
  { devices: data?.confirmed ?? 0, words: "confirmed", label: "Confirmed", colour: "bg-state-confirmed" },
  { devices: data?.on_trial ?? 0, words: "on trial", label: "On trial", colour: "bg-state-trial" },
  { devices: data?.not_yet_reported ?? 0, words: "not yet reported", label: "Not yet reported", colour: "bg-state-waiting" },
  { devices: data?.reverted.devices ?? 0, words: "reverted", label: "Reverted", colour: "bg-state-reverted" },
];

export function HealthBar({ data, big = false }: { data: DeviceCounts | undefined; big?: boolean }) {
  const parts = healthParts(data).filter((part) => part.devices > 0);
  const said = parts.map((part) => `${count(part.devices)} ${part.words}`).join(", ") || "On no devices";
  return (
    <span role="img" aria-label={said} title={said} className={cn("flex gap-px overflow-hidden bg-surface-muted", big ? "h-3.5 rounded" : "h-2 rounded-sm")}>
      {parts.map((part) => (
        <i key={part.words} className={`block min-w-[3px] ${part.colour}`} style={{ flex: `${part.devices} 0 0` }} />
      ))}
    </span>
  );
}

/** The devices a flag is on for, as one bar: confirmed, on trial, yet to report, reverted. */
export function Health({ name, project, dropped, enabled }: { name: string; project: string | undefined; dropped: boolean; enabled: boolean }) {
  // One call a flag, so it is not made again on a timer. A list that returns the counts
  // itself replaces this.
  const { data } = useStatus(name, project, { enabled, refetchInterval: false });
  if (!enabled) return <span className="text-xs text-ink-muted">—</span>;
  return (
    <>
      <HealthBar data={data} />
      <span className="block truncate text-xs text-ink-muted">
        {!data
          ? "…"
          : dropped
            ? `${count(data.confirmed + data.on_trial)} last reported it on`
            : data.reverted.devices > 0
            ? `${count(data.reverted.devices)} reverted`
            : `${count(data.on_for)} ${devicesWord(data.on_for)}`}
      </span>
    </>
  );
}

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
      className="relative block h-5 w-[34px] shrink-0 cursor-pointer rounded-full bg-state-waiting aria-checked:bg-state-confirmed disabled:cursor-default disabled:opacity-40"
    >
      <span className={cn("absolute top-[3px] size-3.5 rounded-full bg-white transition-[left]", on ? "left-[17px]" : "left-[3px]")} />
    </ChangeButton>
  );
}

/** When the flag was last changed, from the change log, which not everyone may read. */
export function Changed({ name, project, enabled }: { name: string; project: string | undefined; enabled: boolean }) {
  const { data } = useQuery({
    queryKey: ["changed", project, name],
    enabled,
    // One call a flag, as for its counts.
    refetchInterval: false,
    queryFn: async () => {
      const log = await answered(
        operator(project).GET("/v1/change-log", { params: { query: { flag: name, limit: 1, sort: "-at" } as never } }),
      );
      return log.entries[0]?.at ?? null;
    },
  });
  if (data === undefined || data === null) return <span className="text-xs text-ink-muted">—</span>;
  return <Ago at={data} />;
}
