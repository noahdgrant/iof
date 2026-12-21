/** The dialogs of the flag list and a flag's page: each change is shown before it is made,
 * with how many devices it turns on and off, and each is made on its own. */
import { useQuery } from "@tanstack/react-query";
import { useState, type ReactNode } from "react";

import { answered, operator } from "../api/client.ts";
import type { components } from "../api/schema";
import { Combobox } from "../components/combobox.tsx";
import { ChangeDialog, Dialog, PREVIEW, type Call, type Context } from "../components/dialog.tsx";
import { field, Labelled } from "../components/form.tsx";
import { Button } from "../components/ui/button.tsx";
import { cn } from "../lib/cn.ts";
import { devicesWord } from "../lib/count.ts";
import { choicesOn } from "../fields/fields.ts";
import { FieldValue } from "../fields/value.tsx";
import { useDeviceSearch, useFields, useGroupSearch, useTemplateRequirement, useTemplates } from "../lib/reads.ts";
import { useSettled } from "../lib/settled.ts";
import { creates as createsWords, gives, turnsOn } from "../templates/template.ts";
import type { Flag } from "./describe.ts";
import { LimitsFields } from "./limits-fields.tsx";
import { limited, limitsOf, type Draft, type Limits } from "./limits.ts";
import { Waits } from "./waits.tsx";
import { does, picks, retries, shareTyped, type Preview } from "./reach.ts";

export type Change = components["schemas"]["FlagChange"];

/** For what a dialog reads when it opens, and not again while the person reads it. */
const ONCE = { gcTime: 0, refetchInterval: false, refetchOnWindowFocus: false } as const;

const readReach = (flag: string, change: Change, { project, csrf }: Context) =>
  answered(
    operator(project).POST("/v1/flags/{name}/preview", {
      params: { path: { name: flag } },
      headers: { "X-IoF-CSRF": csrf },
      body: change,
    }),
  );

/** What the change does, read from the preview when the dialog opens or the change does,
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
export const switchOf = (flag: Flag, on: boolean): Switch => (flag.disabled ? "enable" : on ? "disable" : "on");

export type Target = { group: string } | { device: string } | "all";

const targetWords = (target: Target) => (target === "all" ? "all devices" : "group" in target ? `group ${target.group}` : `device ${target.device}`);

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

/** What a change does to devices, where a dialog says it: once it is known, it is read out. */
export const ReachLine = ({ children }: { children: ReactNode }) => (
  <p className="mt-2 min-h-5 font-medium" aria-live="polite">
    {children}
  </p>
);

/** What a change does to devices and, for a percentage, which it picks. A frozen flag's
 * devices see none of it until it is unfrozen, which `waits` says, so only the picks are told. */
function Impact(props: { preview: Preview | undefined; percent: number | undefined; group: boolean; waits: boolean }) {
  const { preview, percent, group, waits } = props;
  return (
    <ReachLine>
      {preview && (
        <>
          {percent !== undefined && preview.picked && <span className="block">{picks(preview.picked, percent, group)}</span>}
          {!waits && <span className="block">{does(preview)}</span>}
        </>
      )}
    </ReachLine>
  );
}

/** Confirms a change to a flag, with how many devices it turns on and off. */
function FlagChange(
  props: Context & {
    flag: string;
    title: string;
    says: string;
    label: string;
    /** Whether the change turns something off or removes it. */
    off: boolean;
    change: Change;
    /** Whether a freeze keeps the change from doing anything yet. */
    waits?: boolean;
    make: Call;
  },
) {
  const { flag, title, says, label, off, change, waits = false, project, onClose, make } = props;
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
      {waits ? <Waits /> : <ReachLine>{reach.data && does(reach.data)}</ReachLine>}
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
  const kept = change === "enable" && flag.state === "kept";
  const ends = change === "enable" && !kept && flag.frozen;
  const says = kept
    ? "On again for every device that declares it, since the flag is closed as kept. Its settings are kept."
    : ends
      ? WORDS.enable.says.replace("every setting of the flag", "every setting of the flag and ends its freeze")
      : WORDS[change].says;
  return (
    <FlagChange
      {...props}
      flag={flag.name}
      title={`${title} ${flag.name}`}
      label={label}
      says={says}
      off={change !== "on" && !kept}
      change={change === "on" ? settingChange("all", "on") : { change }}
      make={() =>
        change === "disable"
          ? api.PUT("/v1/flags/{name}/disable", at)
          : change === "enable"
            ? api.DELETE("/v1/flags/{name}/disable", at)
            : putSetting(flag.name, "all", "on", props)
      }
    />
  );
}

/** Confirms a setting turned on or off for a target, or cleared. */
export function SettingChange(props: Context & { flag: string; target: Target; value: "on" | "off" | "unset"; waits: boolean }) {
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
  return <FlagChange {...props} {...words} off={value !== "on"} change={settingChange(target, value)} make={() => putSetting(flag, target, value, props)} />;
}

/** Retries the flag on one device, or on every device that reverted it. A retry says how
 * many devices it was made on, since that may be none. With `asks` the device is typed in, by
 * a person who may not read which reverted it. */
export function Retry(props: Context & { flag: string; device?: string; asks?: boolean; frozen: boolean }) {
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
      {props.frozen && <p className="mt-2 text-warn">The flag is frozen, so a device that reverted it before that stays off until it is unfrozen.</p>}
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
          (device && reach.data.devices === undefined ? "Reaches the device at its next check-in, if it reverted the flag." : retries(reach.data))}
      </ReachLine>
    </ChangeDialog>
  );
}

/** What creating `flag` from `template` with `limits` does to devices, read once all rest. */
function useCreates(flag: string, template: string, limits: Limits | undefined, { project, csrf }: Context) {
  return useQuery({
    ...ONCE,
    queryKey: [PREVIEW, project, "template", template, flag, limits],
    enabled: flag !== "" && template !== "" && limits !== undefined,
    queryFn: () =>
      answered(
        operator(project).POST("/v1/flag-templates/{name}/preview", {
          params: { path: { name: template } },
          headers: { "X-IoF-CSRF": csrf },
          body: { flag, limits },
        }),
      ),
  });
}

/** Creates a flag, from one of the project's templates where it has any: only from one
 * where the project requires it (IOF-362). Limits given here are the flag's from the start,
 * and narrow a template's (IOF-368, IOF-369). A template that turns the flag on says first how
 * many devices it does, and a decision hook's refusal is shown here. */
export function CreateFlag(props: Context) {
  const { project, csrf, onClose } = props;
  const [name, setName] = useState("");
  const [description, setDescription] = useState("");
  const templates = useTemplates(project);
  const requirement = useTemplateRequirement(project);
  const required = requirement.data?.required ?? false;
  const offered = templates.data?.templates ?? [];
  const [picked, setPicked] = useState<string>();
  // A template deleted while the form is open is no longer picked, and the form says so until
  // another is.
  const [gone, setGone] = useState<string>();
  if (picked && templates.data && !offered.some((each) => each.name === picked)) {
    setGone(picked);
    setPicked(undefined);
  }
  // Where one is required and there is only one, it is the one.
  const template = picked ?? (required && gone === undefined && offered.length === 1 ? (offered[0]?.name ?? "") : "");
  const chosen = offered.find((each) => each.name === template);
  const [drafts, setDrafts] = useState<Draft[]>([]);
  const [hardware, setHardware] = useState<string[]>([]);
  const limits = limitsOf(drafts, hardware);
  const defined = useFields(project);
  // Only what the person set: the template's values show through the rest.
  const [set, setSet] = useState<Record<string, string>>({});
  const given = chosen?.fields ?? {};
  // Left empty, a field the template gives a value is to have none. One deleted since is left out.
  const fields = Object.fromEntries(
    (defined.data?.flag ?? []).flatMap((each) => (set[each] || (set[each] === "" && given[each]) ? [[each, set[each] || null]] : [])),
  );
  // The fields are shown with their values below.
  const starts = chosen ? gives({ ...chosen, fields: {} }) : [];
  const flag = name.trim();
  // The name and limits as they rest, so a preview is not read for each key typed.
  const typed = JSON.stringify([flag, limits]);
  const settled = useSettled(typed);
  const rests = typed === settled;
  const creates = useCreates(chosen && rests ? flag : "", chosen?.name ?? "", limits, props);
  const needs = required && !chosen;
  const ready = flag !== "" && limits !== undefined && !needs && gone === undefined && (!chosen || (rests && creates.isSuccess));
  return (
    <ChangeDialog
      title="Create flag"
      project={project}
      onClose={onClose}
      label="Create"
      ready={ready}
      refused={
        gone !== undefined
          ? `The template ${gone} was deleted. Choose another.`
          : (templates.error ?? requirement.error ?? defined.error ?? (chosen && rests ? creates.error : null))?.message
      }
      change={() =>
        operator(project).POST("/v1/flags", {
          headers: { "X-IoF-CSRF": csrf },
          body: {
            name: flag,
            ...(chosen ? { template: chosen.name } : {}),
            // Left empty, a template's own description is the flag's.
            ...(chosen && description.trim() === "" ? {} : { description: description.trim() }),
            ...(limits && limited(limits) ? { limits } : {}),
            ...(Object.keys(fields).length > 0 ? { fields } : {}),
          },
        })
      }
    >
      <Labelled label="Name">
        <input data-start required className={`${field} font-mono`} value={name} onChange={(e) => setName(e.target.value)} placeholder="adaptive-sampling" />
      </Labelled>
      {(offered.length > 0 || required) && (
        <Labelled label="Template">
          <select
            required={required}
            className={field}
            value={template}
            onChange={(event) => {
              setPicked(event.target.value);
              setGone(undefined);
            }}
          >
            {required ? (
              <option value="" disabled>
                Choose a template
              </option>
            ) : (
              <option value="">None</option>
            )}
            {offered.map((each) => (
              <option key={each.name} value={each.name}>
                {each.name}
              </option>
            ))}
          </select>
        </Labelled>
      )}
      {required && <p className="mb-3 text-ink-muted">The project requires every new flag to be created from one of its templates.</p>}
      <Labelled label="Description">
        <input
          className={field}
          value={description}
          onChange={(e) => setDescription(e.target.value)}
          placeholder={chosen?.description || "What it changes on the device"}
        />
      </Labelled>
      {chosen && (
        <div aria-label="What the template gives" role="group" className="mb-1 rounded-md bg-surface-muted px-3 py-2 text-xs">
          <p className="mb-1 text-ink-muted">The flag starts with what {chosen.name} gives, and you as an owner:</p>
          {starts.length === 0 ? (
            <p>{Object.keys(given).length > 0 ? "Its values of the flag fields below." : "Nothing else."}</p>
          ) : (
            <ul>
              {starts.map((line) => (
                <li key={line} className="break-words">
                  {line}
                </li>
              ))}
            </ul>
          )}
        </div>
      )}
      <LimitsFields
        legend={chosen ? `Limits, which narrow those of ${chosen.name}` : "Limits: the firmware and hardware it works on"}
        drafts={drafts}
        hardware={hardware}
        onDrafts={setDrafts}
        onHardware={setHardware}
      />
      {defined.data && defined.data.flag.length > 0 && (
        <fieldset className="mt-3">
          <legend className="mb-1 font-semibold">Flag fields</legend>
          {defined.data.flag.map((each) => (
            <Labelled key={each} label={each}>
              <FieldValue
                value={set[each] ?? given[each] ?? ""}
                choices={choicesOn(defined.data, "flag")[each]}
                onChange={(value) => setSet({ ...set, [each]: value })}
              />
            </Labelled>
          ))}
        </fieldset>
      )}
      <ReachLine>
        {chosen && creates.data && rests && (
          <>
            <span className="block">{createsWords(creates.data.effect)}</span>
            {turnsOn(chosen) && <span className="block font-normal text-ink-muted">Decision hooks are asked before the flag is made.</span>}
          </>
        )}
      </ReachLine>
    </ChangeDialog>
  );
}

/** A setting for all devices as a percentage: on is 100, off and none are 0. */
export const percentOf = (value: string | null | undefined) => (value === "on" ? 100 : value?.endsWith("%") ? Number(value.slice(0, -1)) : 0);

const valueOf = (percent: number) => (percent >= 100 ? "on" : percent <= 0 ? "off" : `${percent}%`);

const CHIPS = [0, 1, 5, 10, 25, 50, 100];

const PercentChips = ({ percent, onPick }: { percent: number | undefined; onPick: (percent: number) => void }) => (
  <div role="group" aria-label="Common shares" className="mb-2 flex flex-wrap gap-1">
    {CHIPS.map((chip) => (
      <button
        key={chip}
        type="button"
        aria-pressed={percent === chip}
        onClick={() => onPick(chip)}
        className="min-h-7 cursor-pointer rounded-md border border-line px-2.5 text-xs aria-pressed:border-primary aria-pressed:bg-primary aria-pressed:text-on-primary"
      >
        {chip}%
      </button>
    ))}
  </div>
);

/** What a group's percentage does to those it leaves out: their other groups decide, and with
 * none that turns it on they get it off, not what all devices get (IOF-57). So 0% is not off. */
const Rest = ({ percent }: { percent: number | undefined }) =>
  percent !== undefined && percent < 100 ? (
    <p>
      The rest of the group is left to their other groups, and is off unless one of them turns it on.
      {percent === 0 && " So 0% is not off."}
    </p>
  ) : null;

/** Changes the share of all devices, or of a group, a flag is on for, showing what it
 * picks and does first. */
export function Rollout(props: Context & { flag: Flag; group?: string }) {
  const { flag, group, onClose } = props;
  const target: Target = group === undefined ? "all" : { group };
  const of = group === undefined ? "all devices" : `group ${group}`;
  const now = percentOf(group === undefined ? flag.settings.all_devices : flag.settings.groups[group]);
  const [typed, setTyped] = useState(String(now));
  const percent = shareTyped(typed);
  const value = percent === undefined ? undefined : valueOf(percent);
  // Each preview reads the whole fleet, so it is asked for once typing rests.
  const settled = useSettled(typed) === typed;
  const reach = useReach(flag.name, value === undefined || !settled ? undefined : settingChange(target, value), props);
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
        On for {now}% of {of} now. {group === undefined ? "Group and device settings still override this." : "Device settings still override this."}
      </p>
      <PercentChips percent={percent} onPick={(chip) => setTyped(String(chip))} />
      <Labelled label={`Share of ${of}, in percent`}>
        <input
          data-start
          type="number"
          min="0"
          max="100"
          step="1"
          className={cn(field, "block w-28")}
          value={typed}
          onChange={(e) => setTyped(e.target.value)}
        />
      </Labelled>
      {group !== undefined && <Rest percent={percent} />}
      <Impact preview={percent === undefined ? undefined : reach.data} percent={percent} group={group !== undefined} waits={flag.frozen !== null} />
      {flag.frozen && <Waits />}
    </ChangeDialog>
  );
}

/** Gives a group or one device a setting it has not got yet. It is typed in, with the ones
 * the server finds for what is typed suggested where the person may read them. */
export function AddTarget(props: Context & { flag: string; kind: "group" | "device"; taken: string[]; reads: boolean; waits: boolean }) {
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
        <Combobox
          data-start
          required
          spellCheck={false}
          className={cn(field, kind === "device" && "font-mono")}
          value={name}
          choices={found.filter((each) => !taken.includes(each))}
          onChange={setName}
        />
      </Labelled>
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
      <Impact preview={ready ? reach.data : undefined} percent={percent} group={kind === "group"} waits={props.waits} />
      {props.waits && <Waits />}
    </ChangeDialog>
  );
}
