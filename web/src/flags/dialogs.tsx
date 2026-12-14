/** The dialogs of the flag list and a flag's page: each change is shown before it is made,
 * with its reach, and each is made on its own. */
import { useQuery } from "@tanstack/react-query";
import { useState, type ReactNode } from "react";

import { answered, operator } from "../api/client.ts";
import type { components } from "../api/schema";
import { ChangeDialog, Dialog, PREVIEW, type Call, type Context } from "../components/dialog.tsx";
import { field, Labelled } from "../components/form.tsx";
import { Button } from "../components/ui/button.tsx";
import { cn } from "../lib/cn.ts";
import { devicesWord } from "../lib/count.ts";
import { useDeviceSearch, useGroupSearch } from "../lib/reads.ts";
import { useSettled } from "../lib/settled.ts";
import type { Flag } from "./describe.ts";
import { lifecycleOf } from "./lifecycle.ts";
import { reaches, shareTyped, takesIn } from "./reach.ts";

export type Change = components["schemas"]["FlagChange"];

/** For what a dialog reads when it opens, and not again while the person reads it. */
export const ONCE = { gcTime: 0, refetchInterval: false, refetchOnWindowFocus: false } as const;

export const readReach = (flag: string, change: Change, { project, csrf }: Context) =>
  answered(
    operator(project).POST("/v1/flags/{name}/preview", {
      params: { path: { name: flag } },
      headers: { "X-IoF-CSRF": csrf },
      body: change,
    }),
  );

/** What the change reaches, read from the preview when the dialog opens or the change does,
 * and not again while the person reads it. */
export function useReach(flag: string, change: Change | undefined, context: Context) {
  return useQuery({
    ...ONCE,
    queryKey: [PREVIEW, context.project, flag, change],
    enabled: change !== undefined,
    queryFn: () => readReach(flag, change!, context),
  });
}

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

/** What a change reaches, where a dialog says it: once it is known, it is read out. */
export const ReachLine = ({ children }: { children: ReactNode }) => (
  <p className="mt-2 min-h-5 font-medium" aria-live="polite">
    {children}
  </p>
);

/** Confirms a change to a flag, with how many devices it reaches. */
function FlagChange(
  props: Context & {
    flag: string;
    title: string;
    says: string;
    label: string;
    /** Whether the change turns something off or removes it. */
    off: boolean;
    change: Change;
    make: Call;
  },
) {
  const { flag, title, says, label, off, change, project, onClose, make } = props;
  const reach = useReach(flag, change, props);
  return (
    <ChangeDialog
      title={title}
      project={project}
      onClose={onClose}
      label={label}
      danger={off}
      ready={reach.isSuccess}
      refused={reach.error?.message}
      change={make}
    >
      <p>{says}</p>
      <ReachLine>{reach.data && reaches(reach.data)}</ReachLine>
    </ChangeDialog>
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
    <FlagChange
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
    <FlagChange
      {...props}
      {...words}
      off={value !== "on"}
      change={settingChange(target, value)}
      make={() => putSetting(flag, target, value, props)}
    />
  );
}

/** Retries the flag on one device, or on every device that reverted it. A retry says how
 * many devices it was made on, since that may be none. With `asks` the device is typed in, by
 * a person who may not read which reverted it. */
export function Retry(props: Context & { flag: string; device?: string; asks?: boolean }) {
  const { flag, asks = false, project, csrf, onClose } = props;
  const [typed, setTyped] = useState("");
  const device = asks ? typed.trim() : props.device;
  const settled = useSettled(device ?? "");
  const asked = !asks || (device !== "" && device === settled);
  const reach = useReach(flag, asked ? { change: "retry", device } : undefined, props);
  const [retried, setRetried] = useState<number>();
  const title = `Retry ${flag}${asks ? " on a device" : device ? ` on ${device}` : ""}`;
  if (retried !== undefined) {
    return (
      <Dialog title={title} project={project} onClose={onClose}>
        <p role="status">
          Retried on {retried} {devicesWord(retried)}.
        </p>
        <div className="mt-4 flex justify-end">
          <Button data-start variant="primary" onClick={onClose}>
            Close
          </Button>
        </div>
      </Dialog>
    );
  }
  return (
    <ChangeDialog
      title={title}
      project={project}
      onClose={onClose}
      label="Retry"
      ready={asked && reach.isSuccess}
      refused={asked ? reach.error?.message : undefined}
      change={() =>
        operator(project).POST("/v1/flags/{name}/retries", {
          params: { path: { name: flag } },
          headers: { "X-IoF-CSRF": csrf },
          body: { device },
        })
      }
      onDone={(made) => setRetried(made.retried)}
    >
      <p>{asks || device ? "The device takes" : "Each device that reverted it takes"} the flag on trial again.</p>
      {asks && (
        <Labelled label="Device ID" className="mt-3">
          <input
            data-start
            required
            autoComplete="off"
            spellCheck={false}
            className={cn(field, "font-mono")}
            value={typed}
            onChange={(event) => setTyped(event.target.value)}
          />
        </Labelled>
      )}
      <ReachLine>
        {asked &&
          reach.data &&
          (device && reach.data.devices === undefined
            ? "Reaches the device at its next check-in, if it reverted the flag."
            : reaches(reach.data))}
      </ReachLine>
    </ChangeDialog>
  );
}

export function CreateFlag({ project, csrf, onClose }: Context) {
  const [name, setName] = useState("");
  const [description, setDescription] = useState("");
  return (
    <ChangeDialog
      title="Create flag"
      project={project}
      onClose={onClose}
      label="Create"
      change={() =>
        operator(project).POST("/v1/flags", {
          headers: { "X-IoF-CSRF": csrf },
          body: { name: name.trim(), description: description.trim() },
        })
      }
    >
      <Labelled label="Name">
        <input data-start required className={`${field} font-mono`} value={name} onChange={(e) => setName(e.target.value)} placeholder="adaptive-sampling" />
      </Labelled>
      <Labelled label="Description">
        <input className={field} value={description} onChange={(e) => setDescription(e.target.value)} placeholder="What it changes on the device" />
      </Labelled>
    </ChangeDialog>
  );
}

/** A setting for all devices as a percentage: on is 100, off and none are 0. */
export const percentOf = (value: string | null | undefined) =>
  value === "on" ? 100 : value?.endsWith("%") ? Number(value.slice(0, -1)) : 0;

const valueOf = (percent: number) => (percent >= 100 ? "on" : percent <= 0 ? "off" : `${percent}%`);

const PRESETS = [0, 1, 5, 10, 25, 50, 100];

const PercentChips = ({ percent, onPick }: { percent: number | undefined; onPick: (percent: number) => void }) => (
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

/** What a group's percentage does to those it leaves out: it decides for them too, so they do
 * not get what all devices get. */
const Rest = ({ percent }: { percent: number | undefined }) =>
  percent !== undefined && percent > 0 && percent < 100 ? <p>The rest of the group gets it off.</p> : null;

/** Changes the share of all devices, or of a group, a flag is on for, showing what it
 * reaches first. */
export function Rollout(props: Context & { flag: Flag; group?: string }) {
  const { flag, group, onClose } = props;
  const target: Target = group === undefined ? "all" : { group };
  const of = group === undefined ? "all devices" : `group ${group}`;
  const now = percentOf(group === undefined ? flag.settings.all_devices : flag.settings.groups[group]);
  const [typed, setTyped] = useState(String(now));
  const percent = shareTyped(typed);
  const value = percent === undefined ? undefined : valueOf(percent);
  const reach = useReach(flag.name, value === undefined ? undefined : settingChange(target, value), props);
  return (
    <ChangeDialog
      title={`Roll out ${flag.name}`}
      project={props.project}
      onClose={onClose}
      label={percent === undefined ? "Set" : `Set to ${percent}%`}
      danger={percent !== undefined && percent < now}
      ready={percent !== undefined && percent !== now && reach.isSuccess}
      refused={reach.error?.message}
      change={() => putSetting(flag.name, target, value!, props)}
    >
      <p className="mb-3 text-ink-muted">
        On for {now}% of {of} now.{" "}
        {group === undefined ? "Group and device settings still override this." : "Device settings still override this."}
      </p>
      <PercentChips percent={percent} onPick={(preset) => setTyped(String(preset))} />
      <Labelled label={`Share of ${of}, in percent`}>
        <input data-start type="number" min="0" max="100" step="1" className={cn(field, "block w-28")} value={typed} onChange={(e) => setTyped(e.target.value)} />
      </Labelled>
      {group !== undefined && <Rest percent={percent} />}
      <ReachLine>{percent !== undefined && reach.data && takesIn(reach.data, percent)}</ReachLine>
    </ChangeDialog>
  );
}

/** Gives a group or one device a setting it has not got yet. It is typed in, with the ones
 * the server finds for what is typed suggested where the person may read them. */
export function AddTarget(props: Context & { flag: string; kind: "group" | "device"; taken: string[]; reads: boolean }) {
  const { flag, kind, taken, reads, project, onClose } = props;
  const [name, setName] = useState("");
  const [serve, setServe] = useState<"on" | "off" | "percent">("on");
  const [share, setShare] = useState("10");
  const chosen = name.trim();
  const settled = useSettled(chosen);
  const percent = serve === "percent" ? shareTyped(share) : undefined;
  const value = serve !== "percent" ? serve : percent === undefined ? undefined : valueOf(percent);
  const target: Target = kind === "group" ? { group: chosen } : { device: chosen };
  const has = taken.includes(chosen);
  const ready = chosen !== "" && chosen === settled && !has && value !== undefined;
  const reach = useReach(flag, ready ? settingChange(target, value) : undefined, props);
  const groups = useGroupSearch(project, settled, { enabled: reads && kind === "group" });
  const devices = useDeviceSearch(project, settled, { enabled: reads && kind === "device" });
  const found = (kind === "group" ? groups.data?.groups.map((group) => group.name) : devices.data?.devices.map((device) => device.id)) ?? [];
  const unread = (kind === "group" ? groups : devices).error;
  return (
    <ChangeDialog
      title={kind === "group" ? `Add a group to ${flag}` : `Add a device to ${flag}`}
      project={project}
      onClose={onClose}
      label={`Add ${kind}`}
      danger={value === "off"}
      ready={ready && reach.isSuccess}
      refused={has ? `The ${kind} ${chosen} has a setting already.` : ((ready ? reach.error : null) ?? unread)?.message}
      change={() => putSetting(flag, target, value!, props)}
    >
      <Labelled label={kind === "group" ? "Group" : "Device ID"}>
        <input
          data-start
          required
          list="targets"
          autoComplete="off"
          spellCheck={false}
          className={cn(field, kind === "device" && "font-mono")}
          value={name}
          onChange={(event) => setName(event.target.value)}
        />
      </Labelled>
      <datalist id="targets">
        {found
          .filter((each) => !taken.includes(each))
          .map((each) => (
            <option key={each} value={each} />
          ))}
      </datalist>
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
            step="1"
            aria-label="Share of the group, in percent"
            className="w-20 rounded-md border border-outline bg-surface px-2 py-1"
            value={share}
            onChange={(event) => setShare(event.target.value)}
          />
        )}
      </fieldset>
      <Rest percent={percent} />
      <ReachLine>{ready && reach.data && (percent === undefined ? reaches(reach.data) : takesIn(reach.data, percent))}</ReachLine>
    </ChangeDialog>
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
