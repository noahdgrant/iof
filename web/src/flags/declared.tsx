/** The devices that still declare a flag, and the firmware versions they run, which is
 * what says who still needs a closed flag's answer. */
import { useQuery } from "@tanstack/react-query";

import { operator, refusal } from "../api/client.ts";
import { count } from "./cells.tsx";

/** What the stale report measures of one flag, for a person who may read devices. */
export function useDeclared(name: string, project: string | undefined, enabled: boolean) {
  return useQuery({
    queryKey: ["stale", project],
    enabled,
    queryFn: async () => {
      const { data, error, response } = await operator(project).GET("/v1/stale-flags");
      if (!data) throw refusal(response.status, error);
      return data;
    },
    select: (report) => report.flags.find((each) => each.name === name),
  });
}

export function Versions({ versions }: { versions: { firmware_version: string | null; devices: number }[] }) {
  const newestFirst = [...versions].sort((a, b) =>
    (b.firmware_version ?? "").localeCompare(a.firmware_version ?? "", undefined, { numeric: true }),
  );
  const most = Math.max(...versions.map((each) => each.devices));
  return (
    <ul aria-label="Devices by firmware version" className="max-h-32 overflow-y-auto">
      {newestFirst.map((each) => (
        <li key={each.firmware_version ?? ""} className="grid grid-cols-[minmax(4.5rem,max-content)_1fr_auto] items-center gap-2.5 py-0.5 text-xs">
          <span className={each.firmware_version ? "font-mono" : "text-ink-muted"}>{each.firmware_version ?? "Unknown version"}</span>
          <span aria-hidden="true" className="h-1.5 rounded-sm bg-surface-muted">
            <span className="block h-full rounded-sm bg-state-waiting" style={{ width: `${(each.devices / most) * 100}%` }} />
          </span>
          <span className="tabular-nums">{count.format(each.devices)}</span>
        </li>
      ))}
    </ul>
  );
}
