/** The rules that decide what a device gets, as a numbered flow in the order the server
 * resolves them, each holding its own controls (design/ui.md, "A flag's page"). */
import { useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import type { ReactNode } from "react";

import { answered, operator } from "../api/client.ts";
import type { components } from "../api/schema";
import { ChangeButton } from "../components/change-button.tsx";
import { Badge } from "../components/ui/badge.tsx";
import { ago } from "../lib/ago.ts";
import { cn } from "../lib/cn.ts";
import { count, devicesWord } from "../lib/count.ts";
import { utc } from "../lib/time.ts";
import { Toggle, type DeviceCounts } from "./cells.tsx";
import type { Flag } from "./describe.ts";
import { keptWords } from "./freeze.tsx";
import { heldOff } from "./kept-off.ts";
import { percentOf, type Switch, type Target } from "./dialogs.tsx";
import { limited, limitWords } from "./limits.ts";
import { picks } from "./reach.ts";
import type { Owner } from "./owners.tsx";

/** What a press on the page asks for, each confirmed before it is made. */
export type Ask =
  | { kind: "switch"; change: Switch }
  | { kind: "freeze"; change: "freeze" | "unfreeze" }
  | { kind: "set"; target: Target; value: "on" | "off" | "unset" }
  | { kind: "rollout"; group?: string }
  | { kind: "add"; add: "group" | "device" }
  | { kind: "retry"; device?: string; asks?: boolean }
  | { kind: "limits" }
  | { kind: "fields" }
  | { kind: "add-owner" }
  | { kind: "remove-owner"; owner: Owner };

/** The changes this person may make to this flag. The server checks each again. */
export interface May {
  disable: boolean;
  freeze: boolean;
  limits: boolean;
  setAll: boolean;
  setGroup: (group: string) => boolean;
  addGroup: boolean;
  setDevice: boolean;
  retry: boolean;
}

const small = "min-h-7 px-2.5 py-0.5 text-xs";

function Step(props: { number: number; title: string; muted?: boolean; aside?: ReactNode; children?: ReactNode }) {
  const { number, title, muted = false, aside, children } = props;
  return (
    <li className="relative pb-3 last:pb-0 [&:not(:last-child)]:after:absolute [&:not(:last-child)]:after:bottom-0 [&:not(:last-child)]:after:left-[26px] [&:not(:last-child)]:after:h-3 [&:not(:last-child)]:after:w-0.5 [&:not(:last-child)]:after:bg-state-waiting">
      <div className={cn("rounded-lg border border-line px-4 py-3", muted ? "border-dashed" : "bg-surface")}>
        <div className="flex min-h-7 flex-wrap items-center gap-2.5">
          <span
            aria-hidden="true"
            className={cn(
              "grid size-[22px] shrink-0 place-items-center rounded-full text-xs font-semibold",
              muted ? "border border-line text-ink-muted" : "bg-surface-muted text-ink",
            )}
          >
            {number}
          </span>
          <h3 className={cn("mr-auto font-semibold", muted && "text-ink-muted")}>{title}</h3>
          {aside}
        </div>
        {children && <div className="pl-8">{children}</div>}
      </div>
    </li>
  );
}

const Row = ({ children }: { children: ReactNode }) => (
  <div className="flex min-h-9 flex-wrap items-center gap-2.5 border-t border-line py-1.5 first:mt-2">{children}</div>
);

const Note = ({ children }: { children: ReactNode }) => <p className="mt-1 text-xs text-ink-muted">{children}</p>;

const Unused = () => <span className="text-xs text-ink-muted">Not in use</span>;

/** A setting of one group or device: its switch, its value and what else may be done. */
function Setting(props: {
  name: ReactNode;
  words: string;
  value: string;
  about?: string;
  /** A line under the row. */
  note?: string;
  may: boolean;
  /** A closed flag's settings are shown, not used, and have no control. */
  unused: boolean;
  onFlip: (value: "on" | "off") => void;
  onClear: () => void;
  onPercent?: () => void;
}) {
  const { name, words, value, about, note, may, unused, onFlip, onClear, onPercent } = props;
  // A group at 0% is a percentage, not off: it leaves its devices to their other groups.
  const on = value !== "off";
  return (
    <>
      <Row>
        <span className={cn("mr-auto min-w-24 break-all", unused && "text-ink-muted")}>{name}</span>
        {about && <span className="text-xs text-ink-muted">{about}</span>}
        <span className="text-xs text-ink-muted">serve</span>
        {!unused && (
          <Toggle
            on={on}
            label={`${words} on`}
            offer={on ? "Turn off for" : "Turn on for"}
            of={words}
            disabled={!may}
            onClick={() => onFlip(on ? "off" : "on")}
          />
        )}
        <b className={cn("w-9 font-semibold", unused && "font-normal text-ink-muted")}>{value}</b>
        {may && (
          <span className="flex gap-1">
            {onPercent && (
              <ChangeButton offer="Percentage for" of={words} className={small} aria-label={`Percentage for ${words}`} onClick={onPercent}>
                Percentage
              </ChangeButton>
            )}
            <ChangeButton offer="Clear the setting of" of={words} className={small} aria-label={`Clear the setting of ${words}`} onClick={onClear}>
              Clear
            </ChangeButton>
          </span>
        )}
      </Row>
      {note && <p className="pb-2 text-xs text-ink-muted">{note}</p>}
    </>
  );
}

/** The devices the flag's page lists before it leads to the Devices page for the rest. */
const FIRST_DEVICES = 5;
/** The values of each part of the breakdown shown before the rest are summed up. */
const SHOWN_VALUES = 4;

const WHY = { reset: "Reset", failure: "Failed its check", lost_contact: "Lost contact", not_given: "No reason given" } as const;

type Reverts = components["schemas"]["FlagReverts"];
type Of = components["schemas"]["RevertsOf"];

/** One part of the breakdown: each value with how many devices it holds, as a number and
 * as a bar of the whole, the most first. A value leads to the Devices page cut down to it. */
function Breakdown(props: {
  title: string;
  total: number;
  rows: { key: string; words: string; devices: number; mono?: boolean; to?: Record<string, string> }[];
  rest: string;
  link: (also: Record<string, string>) => ReactNode;
}) {
  const { title, total, rows, rest, link } = props;
  const shown = rows.slice(0, SHOWN_VALUES);
  const others = rows.slice(SHOWN_VALUES);
  const left = others.reduce((sum, row) => sum + row.devices, 0);
  return (
    <section aria-label={title} className="min-w-0">
      <h4 className="text-xs font-semibold text-ink-muted">{title}</h4>
      <ul className="mt-1 grid gap-1">
        {shown.map((row) => (
          <li key={row.key} className="grid grid-cols-[minmax(0,1fr)_auto] items-center gap-x-2 text-xs">
            <span className={cn("truncate", row.mono && "font-mono")} title={row.words}>
              {row.to ? link(row.to) : row.words}
            </span>
            <span className="text-right tabular-nums">{count(row.devices)}</span>
            <span aria-hidden="true" className="col-span-2 h-1 overflow-hidden rounded-full bg-surface-muted">
              <span className="block h-full rounded-full bg-state-reverted" style={{ width: `${(row.devices / Math.max(total, 1)) * 100}%` }} />
            </span>
          </li>
        ))}
        {others.length > 0 && (
          <li className="text-xs text-ink-muted">
            {count(others.length)} other {rest}, {count(left)} {devicesWord(left)}
          </li>
        )}
      </ul>
    </section>
  );
}

/** Each version or revision as a row of the breakdown. One no device reported can't be
 * filtered by. */
const valueRows = (many: Of[], filter: "firmware" | "hardware") =>
  many.map((each) => ({
    key: each.value ?? "",
    words: each.value ?? "None reported",
    devices: each.devices,
    mono: each.value !== null,
    to: each.value === null ? undefined : { [filter]: each.value },
  }));

/** What the devices that report the flag reverted have in common, the first few of them
 * with a retry for each, and a link to them all on the Devices page. Both reads are cheap
 * on a large fleet: one counts, and the other reads a few devices. */
function Reverted(props: { flag: Flag; project: string | undefined; may: boolean; ask: (ask: Ask) => void }) {
  const { flag, project, may, ask } = props;
  const name = flag.name;
  const reverts = useQuery({
    queryKey: ["reverts", project, name],
    queryFn: () => answered(operator(project).GET("/v1/flags/{name}/reverts", { params: { path: { name } } })),
  });
  const first = useQuery({
    queryKey: ["devices", project, "reverted", name],
    queryFn: () =>
      answered(
        operator(project).GET("/v1/devices", {
          params: { query: { flag: name, state: "reverted", limit: FIRST_DEVICES } },
        }),
      ),
  });
  const failed = reverts.error ?? first.error;
  if (failed) return <Note>{failed.message}</Note>;
  if (!reverts.data || !first.data) return <Note>Loading…</Note>;
  const counted: Reverts = reverts.data;
  const total = counted.devices;
  const devices = first.data.devices.flatMap((device) => {
    const held = device.flags.find((each) => each.name === name);
    return held ? [{ device, held }] : [];
  });
  const filtered = { project, flag: name, state: "reverted" };
  const link = (also: Record<string, string>) => {
    const words = Object.values(also)[0];
    return (
      <Link to="/devices" search={{ ...filtered, ...also }} className="no-underline hover:underline" title={`Show the devices with ${words}`}>
        {words}
      </Link>
    );
  };
  const reasons = (Object.keys(WHY) as (keyof typeof WHY)[])
    .map((reason) => ({ key: reason, words: WHY[reason], devices: counted.reasons[reason] }))
    .filter((row) => row.devices > 0)
    .sort((a, b) => b.devices - a.devices);
  const more = (first.data.total ?? devices.length) > devices.length;

  return (
    <>
      {total > 0 && (
        <div className="mt-2 grid gap-4 sm:grid-cols-3">
          <Breakdown title="Why" total={total} rows={reasons} rest="reasons" link={link} />
          <Breakdown title="Firmware" total={total} rows={valueRows(counted.firmware, "firmware")} rest="versions" link={link} />
          <Breakdown title="Hardware" total={total} rows={valueRows(counted.hardware, "hardware")} rest="revisions" link={link} />
        </div>
      )}
      {devices.length > 0 && (
        <table className="mt-3 w-full border-collapse border-t border-line text-left">
          <caption className="sr-only">{more ? `The first ${count(devices.length)} devices` : "The devices"}</caption>
          <thead className="border-b border-line text-xs font-medium text-ink-muted">
            <tr>
              <th className="py-1.5 pr-3 font-medium">Device</th>
              <th className="py-1.5 pr-3 font-medium">Why</th>
              <th className="hidden py-1.5 pr-3 font-medium sm:table-cell">Firmware</th>
              <th className="hidden py-1.5 pr-3 font-medium sm:table-cell">Hardware</th>
              <th className="py-1.5 pr-3 text-right font-medium">Last check-in</th>
              <th className="py-1.5">
                <span className="sr-only">Retry</span>
              </th>
            </tr>
          </thead>
          <tbody>
            {devices.map(({ device, held }) => (
              <tr key={device.id} className="border-b border-line last:border-b-0">
                <td className="py-1.5 pr-3 font-mono text-xs">
                  <Link to="/devices/$id" params={{ id: device.id }} search={{ project }} className="no-underline hover:underline">
                    {device.id}
                  </Link>
                </td>
                <td className="py-1.5 pr-3 text-xs">{WHY[held.revert_reason ?? "not_given"]}</td>
                {/* In the order of the breakdown above, so that a row reads as its columns do. A narrow
                    window has the breakdown alone. */}
                <td className={cn("hidden py-1.5 pr-3 text-xs sm:table-cell", device.firmware_version !== null && "font-mono")}>
                  {device.firmware_version ?? "None reported"}
                </td>
                <td className={cn("hidden py-1.5 pr-3 text-xs sm:table-cell", device.hardware_revision !== null && "font-mono")}>
                  {device.hardware_revision ?? "None reported"}
                </td>
                <td className="py-1.5 pr-3 text-right text-xs text-ink-muted" title={utc(device.last_check_in)}>
                  {ago(device.last_check_in)}
                </td>
                <td className="py-1.5 text-right">
                  {held.retry !== null ? (
                    <span className="text-xs text-ink-muted">Retry sent</span>
                  ) : (
                    may && (
                      <ChangeButton
                        offer="Retry on"
                        of={device.id}
                        className={small}
                        aria-label={`Retry on ${device.id}`}
                        onClick={() => ask({ kind: "retry", device: device.id })}
                      >
                        Retry
                      </ChangeButton>
                    )
                  )}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
      {more && (
        <Link to="/devices" search={filtered} className="mt-2 inline-block text-xs">
          All {count(first.data.total ?? total)} on the Devices page
        </Link>
      )}
    </>
  );
}

export function Rules(props: {
  flag: Flag;
  project: string | undefined;
  counts: DeviceCounts | undefined;
  may: May;
  readsDevices: boolean;
  ask: (ask: Ask) => void;
}) {
  const { flag, project, counts, may, readsDevices, ask } = props;
  const lifecycle = flag.state;
  const closed = lifecycle !== "active";
  const dropped = lifecycle === "dropped";
  const disabled = flag.disabled;
  const frozen = flag.frozen;
  // What a freeze or a closing decides before any setting does.
  const over = closed || frozen !== null;
  let last = 0;
  const number = () => ++last;
  const { firmware = [], hardware = [] } = flag.limits;
  const limits = limited(flag.limits);
  const reverted = counts?.reverted.devices ?? 0;
  const devices = Object.entries(flag.settings.devices);
  const grouped = Object.entries(flag.settings.groups);
  const all = flag.settings.all_devices;
  const share = percentOf(all);
  // Which groups hold devices that declare the flag off it, as the status counts them.
  const held = heldOff(counts?.standing);

  return (
    <ol aria-label="Targeting rules">
      <Step
        number={number()}
        title="Standing exclusions"
        muted={held === undefined}
        aside={held ? <Badge kind="crit">Off for their devices</Badge> : readsDevices && counts && <Unused />}
      >
        {held ? (
          <Note>
            The project's standing exclusions keep it off for {held}, whatever the rules below say.{" "}
            <Link to="/standards" hash="exclusions" search={{ project }}>
              See them
            </Link>
          </Note>
        ) : (
          !readsDevices && <Note>You can't see devices, so the devices the project's standing exclusions hold are not counted.</Note>
        )}
      </Step>

      <Step number={number()} title="Closed as dropped" muted={!dropped} aside={dropped ? <Badge kind="crit">Off for every device</Badge> : <Unused />} />

      <Step
        number={number()}
        title="Disabled"
        muted={!disabled || dropped}
        aside={disabled && !dropped ? <Badge kind="crit">Off for every device</Badge> : <Unused />}
      >
        {!disabled && !dropped && <Note>Disabling turns the flag off on every device, whatever the rules below say, until someone enables it.</Note>}
        {disabled && (
          <Note>
            Disabled by {disabled.by}, <span title={utc(disabled.at)}>{ago(disabled.at)}</span>. The rules below are not reached until the flag is enabled.
          </Note>
        )}
      </Step>

      <Step
        number={number()}
        title="Supported devices"
        muted={!limits || dropped}
        aside={
          <>
            {(!limits || dropped) && <Unused />}
            {may.limits && (
              <ChangeButton offer="Edit limits" className={small} onClick={() => ask({ kind: "limits" })}>
                Edit limits
              </ChangeButton>
            )}
          </>
        }
      >
        {!limits && !dropped && <Note>The flag works on every firmware version and hardware revision.</Note>}
        {limits && (
          <>
            <Note>The flag can only be on for devices with{hardware.length > 0 && firmware.length > 0 ? " both" : ""}:</Note>
            <dl className="mt-1 grid grid-cols-[auto_1fr] gap-x-4 text-xs">
              {hardware.length > 0 && (
                <>
                  <dt className="text-ink-muted">Hardware</dt>
                  <dd>{hardware.join(" or ")}</dd>
                </>
              )}
              {firmware.length > 0 && (
                <>
                  <dt className="text-ink-muted">Firmware</dt>
                  <dd>{firmware.map(limitWords).join(" or ")}</dd>
                </>
              )}
            </dl>
            <Note>It stays off on every other device. The rules below decide for these.</Note>
          </>
        )}
      </Step>

      <Step
        number={number()}
        title="Devices that reverted it stay off"
        muted={(readsDevices && reverted === 0) || dropped}
        aside={
          !readsDevices ? (
            // Whether any device reverted it is not theirs to see, so a retry is always offered.
            may.retry && (
              <>
                <ChangeButton offer="Retry a device" className={small} onClick={() => ask({ kind: "retry", asks: true })}>
                  Retry a device
                </ChangeButton>
                <ChangeButton offer="Retry all" className={small} onClick={() => ask({ kind: "retry" })}>
                  Retry all
                </ChangeButton>
              </>
            )
          ) : reverted === 0 ? (
            counts && <Unused />
          ) : (
            <>
              <span className="text-xs text-ink-muted">
                {count(reverted)} {devicesWord(reverted)}
              </span>
              {may.retry && (
                <ChangeButton offer="Retry all" className={small} onClick={() => ask({ kind: "retry" })}>
                  Retry all
                </ChangeButton>
              )}
            </>
          )
        }
      >
        {dropped ? null : !readsDevices ? (
          <Note>You can't see devices, so these are not listed.</Note>
        ) : (
          reverted > 0 && <Reverted flag={flag} project={project} may={may.retry} ask={ask} />
        )}
      </Step>

      <Step
        number={number()}
        title="Closed as kept"
        muted={lifecycle !== "kept" || Boolean(disabled)}
        aside={lifecycle === "kept" && !disabled ? <Badge kind="good">On for every other device</Badge> : <Unused />}
      />

      <Step
        number={number()}
        title="Frozen"
        muted={!frozen || Boolean(disabled)}
        aside={frozen && !disabled ? <Badge>Off for every other device</Badge> : <Unused />}
      >
        {frozen ? (
          <>
            <p className="mt-1">{keptWords(disabled ? undefined : counts?.on_for)}</p>
            <Note>
              Frozen by {frozen.by}, <span title={utc(frozen.at)}>{ago(frozen.at)}</span>. The rules below are not used until the flag is unfrozen, and changing
              them does nothing until then.
            </Note>
          </>
        ) : (
          !closed && <Note>Freezing keeps the flag on the devices that have it and gives it to no other, whatever the rules below say.</Note>
        )}
      </Step>

      <Step
        number={number()}
        title="Individual devices"
        muted={over || devices.length === 0}
        aside={
          <>
            {(over || devices.length === 0) && <Unused />}
            {may.setDevice && (
              <ChangeButton offer="Add device" className={small} onClick={() => ask({ kind: "add", add: "device" })}>
                Add device
              </ChangeButton>
            )}
          </>
        }
      >
        {!closed && devices.length === 0 && (
          <Note>No device is set on its own. Use this to turn the flag on for a unit on your bench, or off for one that misbehaves.</Note>
        )}
        {devices.map(([device, value]) => (
          <Setting
            key={device}
            name={
              <span className="font-mono text-xs">
                {readsDevices ? (
                  <Link to="/devices/$id" params={{ id: device }} search={{ project }} className="no-underline hover:underline">
                    {device}
                  </Link>
                ) : (
                  device
                )}
              </span>
            }
            words={`device ${device}`}
            value={value}
            may={may.setDevice}
            unused={closed}
            onFlip={(value) => ask({ kind: "set", target: { device }, value })}
            onClear={() => ask({ kind: "set", target: { device }, value: "unset" })}
          />
        ))}
      </Step>

      <Step
        number={number()}
        title="Device groups"
        muted={over || grouped.length === 0}
        aside={
          <>
            {(over || grouped.length === 0) && <Unused />}
            {may.addGroup && (
              <ChangeButton offer="Add group" className={small} onClick={() => ask({ kind: "add", add: "group" })}>
                Add group
              </ChangeButton>
            )}
          </>
        }
      >
        {!closed && grouped.length > 1 && (
          <div className="mb-2">
            <Note>A device in several groups is off if any of them says off.</Note>
          </div>
        )}
        {grouped.map(([group, value]) => {
          // The flag's own answer says, without reading the group's members.
          const size = flag.group_sizes?.[group];
          const percent = value.endsWith("%") ? percentOf(value) : undefined;
          const partial = percent !== undefined && percent < 100;
          const rollout = percent !== undefined ? flag.rollouts?.groups[group] : undefined;
          return (
            <Setting
              key={group}
              // The server answers with the groups they reach, so each has a page for them.
              name={
                readsDevices ? (
                  <Link to="/groups/$name" params={{ name: group }} search={{ project }} className="no-underline hover:underline">
                    {group}
                  </Link>
                ) : (
                  group
                )
              }
              words={`group ${group}`}
              value={value}
              // The group's size, which is not how many it turns on: a device's own setting
              // or another group's off decides for some of them.
              about={partial ? "the rest left to their other groups" : size === undefined ? undefined : `${count(size)} ${devicesWord(size)} in the group`}
              note={rollout && percent !== undefined ? picks(rollout, percent, true) : undefined}
              may={may.setGroup(group)}
              unused={closed}
              onFlip={(value) => ask({ kind: "set", target: { group }, value })}
              onClear={() => ask({ kind: "set", target: { group }, value: "unset" })}
              onPercent={() => ask({ kind: "rollout", group })}
            />
          );
        })}
      </Step>

      <Step number={number()} title="All devices" muted={over || all === null} aside={(over || all === null) && <Unused />}>
        <div className={cn("mt-2 flex flex-wrap items-center gap-2.5", closed && "text-ink-muted")}>
          <span>Turn on for</span>
          {may.setAll ? (
            <ChangeButton
              offer="Edit the share of all devices"
              aria-label={`Edit the share of all devices, now ${share}%`}
              className="min-w-20 justify-between gap-3"
              onClick={() => ask({ kind: "rollout" })}
            >
              {share}% <span aria-hidden="true">▾</span>
            </ChangeButton>
          ) : (
            <b className="font-semibold">{share}%</b>
          )}
          <span className="mr-auto">of the remaining devices</span>
          {may.setAll && (
            <span className="flex gap-1">
              {all !== "on" && (
                <ChangeButton offer="Turn on for all devices" className={small} onClick={() => ask({ kind: "set", target: "all", value: "on" })}>
                  Turn on
                </ChangeButton>
              )}
              {all !== "off" && (
                <ChangeButton offer="Turn off for all devices" className={small} onClick={() => ask({ kind: "set", target: "all", value: "off" })}>
                  Turn off
                </ChangeButton>
              )}
              {all !== null && (
                <ChangeButton offer="Clear the setting for all devices" className={small} onClick={() => ask({ kind: "set", target: "all", value: "unset" })}>
                  Clear
                </ChangeButton>
              )}
            </span>
          )}
        </div>
        {all === null && <Note>No setting for all devices.</Note>}
        {share > 0 && share < 100 && flag.rollouts?.all_devices && <Note>{picks(flag.rollouts.all_devices, share, false)}</Note>}
      </Step>

      <Step number={number()} title="Otherwise off" muted={over} aside={over ? <Unused /> : <Badge>Off</Badge>}>
        {!over && <Note>A device that no rule above matches runs with the flag off.</Note>}
      </Step>
    </ol>
  );
}
