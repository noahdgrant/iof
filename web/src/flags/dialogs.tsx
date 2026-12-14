/** The dialogs of the flag list and a flag's page: each change is shown before it is made,
 * with its reach, and each is made on its own. */
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useEffect, useRef, useState, type KeyboardEvent, type ReactNode } from "react";

import { operator, refusal } from "../api/client.ts";
import type { components } from "../api/schema";
import { Button } from "../components/ui/button.tsx";
import { cn } from "../lib/cn.ts";
import type { Flag } from "./describe.ts";
import { lifecycleOf } from "./lifecycle.ts";

type Change = components["schemas"]["FlagChange"];
type Reach = components["schemas"]["Preview"];

/** What a dialog that changes something is given besides the change. */
export interface Context {
  project: string | undefined;
  csrf: string;
  onClose: () => void;
}

export function Dialog(props: { title: string; project?: string; onClose: () => void; className?: string; children: ReactNode }) {
  const { title, project, onClose, className, children } = props;
  const dialog = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    dialog.current?.showModal();
    // React's autoFocus runs before the dialog shows, so the start is chosen here.
    dialog.current?.querySelector<HTMLElement>("[data-start]")?.focus();
  }, []);
  return (
    <dialog
      ref={dialog}
      aria-label={title}
      onClose={onClose}
      className={cn("m-auto w-[min(460px,90%)] rounded-[10px] bg-surface p-[22px] text-ink shadow-2xl", className)}
    >
      <h2 className="mb-2 text-[17px] font-semibold break-words">{title}</h2>
      {project !== undefined && project !== "default" && <p className="mb-2 text-xs text-ink-muted">In the project {project}</p>}
      {children}
    </dialog>
  );
}

export const Failure = ({ message }: { message: string | undefined }) =>
  message ? (
    <p role="alert" className="mt-2 text-crit">
      {message}
    </p>
  ) : null;

/** What the change reaches, read from the preview when the dialog opens or the change does. */
export function useReach(flag: string, change: Change | undefined, { project, csrf }: Context) {
  return useQuery({
    queryKey: ["preview", project, flag, change],
    enabled: change !== undefined,
    gcTime: 0,
    queryFn: async () => {
      const { data, error, response } = await operator(project).POST("/v1/flags/{name}/preview", {
        params: { path: { name: flag } },
        headers: { "X-IoF-CSRF": csrf },
        body: change!,
      });
      if (!data) throw refusal(response.status, error);
      return data;
    },
  });
}

/** Makes a change, keeping the refusal, the API's own words, if there is one. */
export function useMake(onDone: () => void) {
  const queries = useQueryClient();
  const [failed, setFailed] = useState<string>();
  const [busy, setBusy] = useState(false);
  const make = async (call: () => Promise<{ error?: unknown; response: Response }>) => {
    setBusy(true);
    const { error, response } = await call();
    setBusy(false);
    if (!response.ok) return setFailed(refusal(response.status, error).message);
    await queries.invalidateQueries();
    onDone();
  };
  return { make, busy, failed };
}

export const devicesWord = (devices: number) => (devices === 1 ? "device" : "devices");

/** Where the change turns something off, Enter in a field leads to Cancel, not to the change. */
const toCancel = (event: KeyboardEvent<HTMLFormElement>) => {
  if (event.key !== "Enter" || !(event.target instanceof HTMLInputElement)) return;
  event.preventDefault();
  event.currentTarget.querySelector<HTMLElement>("[data-cancel]")?.focus();
};

export type Switch = "disable" | "enable" | "on";

/** What flipping a flag's switch does: an on flag is disabled, a disabled one is
 * enabled, and one set for no device is turned on for all of them. */
export const switchOf = (flag: Flag, on: boolean): Switch => (flag.killed ? "enable" : on ? "disable" : "on");

export type Target = { group: string } | { device: string } | "all";

const targetWords = (target: Target) =>
  target === "all" ? "all devices" : "group" in target ? `group ${target.group}` : `device ${target.device}`;

/** The API call that sets, or with `unset` clears, a flag's setting for a target. */
function putSetting(flag: string, target: Target, value: string, { project, csrf }: Context) {
  const api = operator(project);
  const headers = { "X-IoF-CSRF": csrf };
  if (target === "all") {
    return api.PUT("/v1/flags/{name}/settings/all", { params: { path: { name: flag } }, headers, body: { value } });
  }
  if ("group" in target) {
    const path = { name: flag, group: target.group };
    return api.PUT("/v1/flags/{name}/settings/groups/{group}", { params: { path }, headers, body: { value } });
  }
  const path = { name: flag, device: target.device };
  return api.PUT("/v1/flags/{name}/settings/devices/{device}", {
    params: { path },
    headers,
    body: { value: value as "on" | "off" | "unset" },
  });
}

const settingChange = (target: Target, value: string): Change => ({ change: "set", value, ...(target === "all" ? {} : target) });

function ChangeDialog(
  props: Context & {
    flag: string;
    title: string;
    says: string;
    label: string;
    /** Whether the change turns something off or removes it. */
    off: boolean;
    change: Change;
    reaches?: (reach: Reach & { devices: number }) => string;
    make: () => Promise<{ error?: unknown; response: Response }>;
  },
) {
  const { flag, title, says, label, off, change, onClose, make } = props;
  const reach = useReach(flag, change, props);
  const making = useMake(onClose);
  const { devices } = reach.data ?? {};
  const reaches =
    props.reaches ?? (({ devices }: { devices: number }) => `Reaches ${devices} ${devicesWord(devices)} at their next check-in.`);
  return (
    <Dialog title={title} project={props.project} onClose={onClose}>
      <p>{says}</p>
      <p className="mt-2 min-h-5 font-medium" aria-live="polite">
        {reach.data && typeof devices === "number" && reaches({ ...reach.data, devices })}
      </p>
      <Failure message={making.failed ?? reach.error?.message} />
      <div className="mt-4 flex justify-end gap-2">
        <Button data-start={off || undefined} onClick={onClose}>
          Cancel
        </Button>
        <Button
          data-start={off ? undefined : true}
          variant={off ? "danger" : "primary"}
          disabled={making.busy || reach.isPending || reach.isError}
          onClick={() => void making.make(make)}
        >
          {label}
        </Button>
      </div>
    </Dialog>
  );
}

const WORDS = {
  disable: { title: "Disable", label: "Disable", says: "Off on every device, whatever its settings say." },
  enable: {
    title: "Enable",
    label: "Enable",
    says: "Unless the server is configured to restore them, this also clears every setting of the flag, so it stays off until you choose who gets it. Limits are kept.",
  },
  on: { title: "Turn on", label: "Turn on", says: "On for all devices." },
} as const;

export function Confirm(props: Context & { flag: Flag; change: Switch }) {
  const { flag, change, project, csrf } = props;
  const api = operator(project);
  const at = { params: { path: { name: flag.name } }, headers: { "X-IoF-CSRF": csrf } };
  const { title, label } = WORDS[change];
  // A flag closed as kept has no settings in use: once enabled it is on again.
  const kept = change === "enable" && lifecycleOf(flag.state) === "kept";
  const says = kept ? "Older firmware gets it on again, since the flag is closed as kept." : WORDS[change].says;
  return (
    <ChangeDialog
      {...props}
      flag={flag.name}
      title={`${title} ${flag.name}`}
      label={label}
      says={says}
      off={change !== "on"}
      change={change === "on" ? settingChange("all", "on") : { change: change === "disable" ? "kill" : "lift" }}
      make={() =>
        change === "disable"
          ? api.PUT("/v1/flags/{name}/kill", at)
          : change === "enable"
            ? api.DELETE("/v1/flags/{name}/kill", at)
            : putSetting(flag.name, "all", "on", props)
      }
    />
  );
}

/** Confirms a setting turned on or off for a target, or cleared. */
export function SettingChange(props: Context & { flag: string; target: Target; value: "on" | "off" | "unset" }) {
  const { flag, target, value } = props;
  const to = targetWords(target);
  const words = {
    on: { title: `Turn ${flag} on for ${to}`, label: "Turn on", says: `The setting for ${to} becomes on.` },
    off: {
      title: `Turn ${flag} off for ${to}`,
      label: "Turn off",
      says: `The setting for ${to} becomes off.${target !== "all" && "group" in target ? " Off wins over another group's on." : ""}`,
    },
    unset: {
      title: `Clear the setting for ${to}`,
      label: "Clear setting",
      says: `${flag} has no setting for ${to} after this, so the rules below it decide.`,
    },
  }[value];
  return (
    <ChangeDialog
      {...props}
      {...words}
      off={value !== "on"}
      change={settingChange(target, value)}
      make={() => putSetting(flag, target, value, props)}
    />
  );
}

/** Retries the flag on one device, or on every device that reverted it. A retry says how
 * many devices it was made on, since that may be none. */
export function Retry(props: Context & { flag: string; device?: string }) {
  const { flag, device, project, csrf, onClose } = props;
  const queries = useQueryClient();
  const reach = useReach(flag, { change: "retry", device }, props);
  const [retried, setRetried] = useState<number>();
  const [failed, setFailed] = useState<string>();
  const [busy, setBusy] = useState(false);
  const retry = async () => {
    setBusy(true);
    const { data, error, response } = await operator(project).POST("/v1/flags/{name}/retries", {
      params: { path: { name: flag } },
      headers: { "X-IoF-CSRF": csrf },
      body: { device },
    });
    setBusy(false);
    if (!data) return setFailed(refusal(response.status, error).message);
    await queries.invalidateQueries();
    setRetried(data.retried);
  };
  const devices = reach.data?.devices;
  return (
    <Dialog title={`Retry ${flag}${device ? ` on ${device}` : ""}`} project={project} onClose={onClose}>
      {retried === undefined ? (
        <p>
          {device ? "The device" : "Each device that reverted it"} takes the flag on again at its next check-in.
          {typeof devices === "number" && ` Reaches ${devices} ${devicesWord(devices)}.`}
        </p>
      ) : (
        <p role="status">
          Retried on {retried} {devicesWord(retried)}.
        </p>
      )}
      <Failure message={failed ?? reach.error?.message} />
      <div className="mt-4 flex justify-end gap-2">
        {retried === undefined ? (
          <>
            <Button onClick={onClose}>Cancel</Button>
            <Button data-start variant="primary" disabled={busy || reach.isPending || reach.isError} onClick={() => void retry()}>
              Retry
            </Button>
          </>
        ) : (
          <Button variant="primary" onClick={onClose}>
            Close
          </Button>
        )}
      </div>
    </Dialog>
  );
}

const field = "mt-1 mb-3 w-full rounded-md border border-outline bg-surface px-2.5 py-1.5";

export function CreateFlag({ project, csrf, onClose }: { project: string | undefined; csrf: string; onClose: () => void }) {
  const queries = useQueryClient();
  const [name, setName] = useState("");
  const [description, setDescription] = useState("");
  const [failed, setFailed] = useState<string>();
  const create = async () => {
    const { error, response } = await operator(project).POST("/v1/flags", {
      headers: { "X-IoF-CSRF": csrf },
      body: { name: name.trim(), description: description.trim() },
    });
    if (!response.ok) return setFailed(refusal(response.status, error).message);
    await queries.invalidateQueries();
    onClose();
  };
  return (
    <Dialog title="Create flag" onClose={onClose}>
      <form
        onSubmit={(event) => {
          event.preventDefault();
          void create();
        }}
      >
        <label className="block text-xs text-ink-muted">
          Name
          <input data-start required className={`${field} font-mono text-ink`} value={name} onChange={(e) => setName(e.target.value)} placeholder="adaptive-sampling" />
        </label>
        <label className="block text-xs text-ink-muted">
          Description
          <input className={`${field} text-ink`} value={description} onChange={(e) => setDescription(e.target.value)} placeholder="What it changes on the device" />
        </label>
        {failed && (
          <p role="alert" className="mb-2 text-crit">
            {failed}
          </p>
        )}
        <div className="flex justify-end gap-2">
          <Button onClick={onClose}>Cancel</Button>
          <Button type="submit" variant="primary">
            Create
          </Button>
        </div>
      </form>
    </Dialog>
  );
}

/** A setting for all devices as a percentage: on is 100, off and none are 0. */
export const percentOf = (value: string | null | undefined) =>
  value === "on" ? 100 : value?.endsWith("%") ? Number(value.slice(0, -1)) : 0;

const valueOf = (percent: number) => (percent >= 100 ? "on" : percent <= 0 ? "off" : `${percent}%`);

const PRESETS = [0, 1, 5, 10, 25, 50, 100];

const PercentChips = ({ percent, onPick }: { percent: number; onPick: (percent: number) => void }) => (
  <div role="group" aria-label="Common shares" className="mb-2 flex flex-wrap gap-1">
    {PRESETS.map((preset) => (
      <button
        key={preset}
        type="button"
        aria-pressed={percent === preset}
        onClick={() => onPick(preset)}
        className="min-h-7 cursor-pointer rounded-md border border-line px-2.5 text-xs aria-pressed:border-primary aria-pressed:bg-primary aria-pressed:text-on-primary"
      >
        {preset}%
      </button>
    ))}
  </div>
);

/** Changes the share of all devices, or of a group, a flag is on for, showing what it
 * reaches first. */
export function Rollout(props: Context & { flag: Flag; group?: string }) {
  const { flag, group, onClose } = props;
  const target: Target = group === undefined ? "all" : { group };
  const of = group === undefined ? "all devices" : `group ${group}`;
  const now = percentOf(group === undefined ? flag.settings.all_devices : flag.settings.groups[group]);
  const [typed, setTyped] = useState(String(now));
  const percent = Number(typed);
  const valid = typed.trim() !== "" && percent >= 0 && percent <= 100;
  const value = valueOf(percent);
  const lowers = valid && percent < now;
  const reach = useReach(flag.name, valid ? settingChange(target, value) : undefined, props);
  const making = useMake(onClose);
  const { devices, in: taken } = reach.data ?? {};
  return (
    <Dialog title={`Roll out ${flag.name}`} project={props.project} onClose={onClose}>
      <p className="mb-3 text-ink-muted">
        On for {now}% of {of} now.{" "}
        {group === undefined ? "Group and device settings still override this." : "Device settings still override this."}
      </p>
      <form
        onKeyDown={lowers ? toCancel : undefined}
        onSubmit={(event) => {
          event.preventDefault();
          if (valid && percent !== now) void making.make(() => putSetting(flag.name, target, value, props));
        }}
      >
        <PercentChips percent={valid ? percent : -1} onPick={(preset) => setTyped(String(preset))} />
        <label className="mb-3 block text-xs text-ink-muted">
          Share of {of}, in percent
          <input data-start type="number" min="0" max="100" step="any" className={cn(field, "w-28 text-ink")} value={typed} onChange={(e) => setTyped(e.target.value)} />
        </label>
        <p className="min-h-6 font-medium" aria-live="polite">
          {valid && typeof devices === "number" && `${taken ?? (percent >= 100 ? devices : 0)} of ${devices} devices get it at their next check-in.`}
        </p>
        <Failure message={making.failed ?? reach.error?.message} />
        <div className="mt-4 flex justify-end gap-2">
          <Button data-cancel onClick={onClose}>
            Cancel
          </Button>
          <Button type="submit" variant={lowers ? "danger" : "primary"} disabled={!valid || percent === now || making.busy || reach.isFetching || reach.isError}>
            {valid ? `Set to ${percent}%` : "Set"}
          </Button>
        </div>
      </form>
    </Dialog>
  );
}

/** Gives a group or one device a setting it has not got yet. */
export function AddTarget(
  props: Context & { flag: string; kind: "group" | "device"; taken: string[]; groups: { name: string; devices: string[] }[] | undefined },
) {
  const { flag, kind, taken, groups, project, onClose } = props;
  const offered = groups?.filter((group) => !taken.includes(group.name));
  const [name, setName] = useState("");
  const [serve, setServe] = useState<"on" | "off" | "percent">("on");
  const [percent, setPercent] = useState("10");
  const chosen = name.trim();
  const value = serve === "percent" ? (percent.trim() === "" ? undefined : valueOf(Number(percent))) : serve;
  const target: Target = kind === "group" ? { group: chosen } : { device: chosen };
  const ready = chosen !== "" && value !== undefined;
  const reach = useReach(flag, ready ? settingChange(target, value) : undefined, props);
  const making = useMake(onClose);
  // Devices to suggest for what is typed, where the person may read them.
  const found = useQuery({
    queryKey: ["devices", project, "suggest", chosen],
    enabled: kind === "device",
    queryFn: async () =>
      (await operator(project).GET("/v1/devices", { params: { query: { q: chosen || undefined, limit: 20 } } })).data?.devices ?? [],
  });
  const { devices, in: within } = reach.data ?? {};
  return (
    <Dialog title={kind === "group" ? `Add a group to ${flag}` : `Add a device to ${flag}`} project={project} onClose={onClose}>
      <form
        onKeyDown={value === "off" ? toCancel : undefined}
        onSubmit={(event) => {
          event.preventDefault();
          if (ready && !reach.isError) void making.make(() => putSetting(flag, target, value, props));
        }}
      >
        <label className="block text-xs text-ink-muted">
          {kind === "group" ? "Group" : "Device ID"}
          {kind === "group" && offered ? (
            <select data-start required className={`${field} text-ink`} value={name} onChange={(e) => setName(e.target.value)}>
              <option value="">Choose a group</option>
              {offered.map((group) => (
                <option key={group.name} value={group.name}>
                  {group.name} ({group.devices.length} {devicesWord(group.devices.length)})
                </option>
              ))}
            </select>
          ) : (
            <input data-start required list="device-ids" autoComplete="off" className={`${field} font-mono text-ink`} value={name} onChange={(e) => setName(e.target.value)} />
          )}
        </label>
        {kind === "device" && (
          <datalist id="device-ids">
            {found.data?.map((device) => (
              <option key={device.id} value={device.id} />
            ))}
          </datalist>
        )}
        <fieldset className="mb-3 flex flex-wrap items-center gap-4">
          <legend className="mb-1 text-xs text-ink-muted">Serve</legend>
          {(kind === "group" ? (["on", "off", "percent"] as const) : (["on", "off"] as const)).map((each) => (
            <label key={each} className="flex min-h-7 cursor-pointer items-center gap-1.5">
              <input type="radio" name="serve" className="accent-primary" checked={serve === each} onChange={() => setServe(each)} />
              {each === "percent" ? "A percentage" : each}
            </label>
          ))}
          {serve === "percent" && (
            <input
              type="number"
              min="0"
              max="100"
              step="any"
              aria-label="Share of the group, in percent"
              className="w-20 rounded-md border border-outline bg-surface px-2 py-1"
              value={percent}
              onChange={(e) => setPercent(e.target.value)}
            />
          )}
        </fieldset>
        <p className="min-h-5 font-medium" aria-live="polite">
          {ready &&
            typeof devices === "number" &&
            (typeof within === "number"
              ? `${within} of ${devices} devices get it at their next check-in.`
              : `Reaches ${devices} ${devicesWord(devices)} at their next check-in.`)}
        </p>
        <Failure message={making.failed ?? (ready ? reach.error?.message : undefined)} />
        <div className="mt-4 flex justify-end gap-2">
          <Button data-cancel onClick={onClose}>
            Cancel
          </Button>
          <Button type="submit" variant={value === "off" ? "danger" : "primary"} disabled={!ready || making.busy || reach.isFetching || reach.isError}>
            Add {kind}
          </Button>
        </div>
      </form>
    </Dialog>
  );
}

/** What freezing will ask, before the server can do it (#286). */
export function Freeze({ flag, onClose }: { flag: Flag; onClose: () => void }) {
  return (
    <Dialog title={`Freeze ${flag.name}`} onClose={onClose}>
      <p>The devices that have it on keep it. No other device gets it, including ones that join a group later.</p>
      <p className="mt-2 text-ink-muted">The server can't freeze a flag yet, so this does nothing.</p>
      <div className="mt-4 flex justify-end gap-2">
        <Button data-start onClick={onClose}>
          Cancel
        </Button>
        <Button variant="primary" disabled>
          Freeze
        </Button>
      </div>
    </Dialog>
  );
}
