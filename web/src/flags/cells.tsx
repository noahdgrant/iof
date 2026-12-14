/** What the flag list and a flag's page both show of a flag. */
import { useQuery } from "@tanstack/react-query";

import { operator, refusal } from "../api/client.ts";
import { ago } from "../lib/ago.ts";
import { cn } from "../lib/cn.ts";
import { utc } from "../lib/time.ts";

export const count = new Intl.NumberFormat("en-US");

/** A flag's state across its devices. */
export function useStatus(name: string, project: string | undefined, { enabled = true, refetchInterval }: { enabled?: boolean; refetchInterval?: number } = {}) {
  return useQuery({
    queryKey: ["status", project, name],
    enabled,
    refetchInterval,
    queryFn: async () => {
      const { data, error, response } = await operator(project).GET("/v1/flags/{name}/status", { params: { path: { name } } });
      if (!data) throw refusal(response.status, error);
      return data;
    },
  });
}

export type DeviceCounts = NonNullable<ReturnType<typeof useStatus>["data"]>;

/** The parts of a flag's bar, in the order they are drawn and said. */
export const healthParts = (data: DeviceCounts | undefined) => [
  { devices: data?.confirmed ?? 0, words: "confirmed", label: "Confirmed", colour: "bg-state-confirmed" },
  { devices: data?.on_trial ?? 0, words: "on trial", label: "On trial", colour: "bg-state-trial" },
  { devices: data?.not_yet_reported ?? 0, words: "waiting for check-in", label: "Waiting for check-in", colour: "bg-state-waiting" },
  { devices: data?.reverted.devices ?? 0, words: "reverted", label: "Reverted", colour: "bg-state-reverted" },
];

export function HealthBar({ data, big = false }: { data: DeviceCounts | undefined; big?: boolean }) {
  const parts = healthParts(data).filter((part) => part.devices > 0);
  const said = parts.map((part) => `${count.format(part.devices)} ${part.words}`).join(", ") || "On no devices";
  return (
    <span role="img" aria-label={said} title={said} className={cn("flex gap-px overflow-hidden bg-surface-muted", big ? "h-3.5 rounded" : "h-2 rounded-sm")}>
      {parts.map((part) => (
        <i key={part.words} className={`block min-w-[3px] ${part.colour}`} style={{ flex: `${part.devices} 0 0` }} />
      ))}
    </span>
  );
}

/** The devices a flag is on for, as one bar: confirmed, on trial, yet to report, reverted. */
export function Health({ name, project, dropped }: { name: string; project: string | undefined; dropped: boolean }) {
  // One call a flag. A list that returns the counts itself replaces this.
  const { data } = useStatus(name, project);
  return (
    <>
      <HealthBar data={data} />
      <span className="block truncate text-xs text-ink-muted">
        {!data
          ? "…"
          : dropped
            ? `${count.format(data.confirmed + data.on_trial)} last reported it on`
            : data.reverted.devices > 0
            ? `${count.format(data.reverted.devices)} reverted`
            : `${count.format(data.on_for)} ${data.on_for === 1 ? "device" : "devices"}`}
      </span>
    </>
  );
}

/** The switch of the mockup: a press asks for the other side, which is then confirmed. */
export function Toggle({ on, label, disabled, onClick }: { on: boolean; label: string; disabled?: boolean; onClick: () => void }) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={on}
      aria-label={label}
      disabled={disabled}
      onClick={onClick}
      className="relative block h-5 w-[34px] shrink-0 cursor-pointer rounded-full bg-state-waiting aria-checked:bg-state-confirmed disabled:cursor-default disabled:opacity-40"
    >
      <span className={cn("absolute top-[3px] size-3.5 rounded-full bg-white transition-[left]", on ? "left-[17px]" : "left-[3px]")} />
    </button>
  );
}

/** When the flag was last changed, from the change log, which not everyone may read. */
export function Changed({ name, project, enabled }: { name: string; project: string | undefined; enabled: boolean }) {
  const { data } = useQuery({
    queryKey: ["changed", project, name],
    enabled,
    queryFn: async () => {
      const { data, error, response } = await operator(project).GET("/v1/change-log", {
        params: { query: { flag: name, limit: 1, sort: "-at" } as never },
      });
      if (!data) throw refusal(response.status, error);
      return data.entries[0]?.at ?? null;
    },
  });
  if (data === undefined || data === null) return <span className="text-xs text-ink-muted">—</span>;
  return (
    <span className="text-xs text-ink-muted" title={utc(data)}>
      {ago(data)}
    </span>
  );
}
