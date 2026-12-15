/** The rules that decide what a device gets, as a numbered flow in the order the server
 * resolves them, each holding its own controls (design/ui.md, "A flag's page"). */
import { useInfiniteQuery, useQueries } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import type { ReactNode } from "react";

import { answered, operator } from "../api/client.ts";
import { ChangeButton } from "../components/change-button.tsx";
import { Badge } from "../components/ui/badge.tsx";
import { Button } from "../components/ui/button.tsx";
import { ago } from "../lib/ago.ts";
import { cn } from "../lib/cn.ts";
import { count, devicesWord } from "../lib/count.ts";
import { utc } from "../lib/time.ts";
import { Toggle, type DeviceCounts } from "./cells.tsx";
import type { Flag } from "./describe.ts";
import { keptWords } from "./freeze.tsx";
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
  const on = value !== "off" && value !== "0%";
  return (
    <>
      <Row>
        <span className={cn("mr-auto min-w-24 break-all", unused && "text-ink-muted")}>{name}</span>
        {about && <span className="text-xs text-ink-muted">{about}</span>}
        <span className="text-xs text-ink-muted">serve</span>
        {!unused && <Toggle on={on} label={`${words} on`} offer={on ? "Turn off for" : "Turn on for"} of={words} disabled={!may} onClick={() => onFlip(on ? "off" : "on")} />}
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

/** The devices that report the flag reverted, with why, and a retry for each. */
function Reverted(props: { flag: Flag; project: string | undefined; may: boolean; ask: (ask: Ask) => void }) {
  const { flag, project, may, ask } = props;
  // The server has no list of one flag's reverted devices: these are every reverted
  // device, a page at a time, less those of other flags.
  const pages = useInfiniteQuery({
    queryKey: ["devices", project, "reverted"],
    initialPageParam: undefined as string | undefined,
    queryFn: ({ pageParam }) =>
      answered(operator(project).GET("/v1/devices", { params: { query: { health: "reverted", limit: 100, cursor: pageParam } } })),
    getNextPageParam: (page) => page.next_cursor,
  });
  const devices = (pages.data?.pages ?? []).flatMap((page) =>
    page.devices.flatMap((device) => {
      const held = device.flags.find((each) => each.name === flag.name && each.state === "reverted");
      return held ? [{ device, held }] : [];
    }),
  );
  const WHY = { reset: "Reset", failure: "Failed its check", lost_contact: "Lost contact" } as const;
  if (pages.isError) return <Note>{pages.error.message}</Note>;
  return (
    <>
      <div className="mt-2 max-h-64 overflow-y-auto border-t border-line">
        <table className="w-full border-collapse text-left">
          <thead className="sr-only">
            <tr>
              <th>Device</th>
              <th>Why</th>
              <th>Last check-in</th>
              <th>Retry</th>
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
                <td className="py-1.5 pr-3 text-xs">{held.revert_reason ? WHY[held.revert_reason] : "No reason given"}</td>
                <td className="py-1.5 pr-3 text-xs text-ink-muted" title={utc(device.last_check_in)}>
                  checked in {ago(device.last_check_in)}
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
      </div>
      {pages.isPending && <Note>Loading…</Note>}
      {pages.hasNextPage && (
        <Button className={cn(small, "mt-2")} disabled={pages.isFetchingNextPage} onClick={() => void pages.fetchNextPage()}>
          Show more devices
        </Button>
      )}
    </>
  );
}

/** How many devices each group holds, those that have not checked in included, as the
 * group's page reads it: the API has no route for one group, so it is found among those whose
 * name holds its own. That is one call a group, so they are not made again on a timer. */
function useGroupSizes(groups: string[], project: string | undefined, enabled: boolean) {
  const read = useQueries({
    queries: groups.map((group) => ({
      queryKey: ["group", project, group, "size"],
      enabled,
      refetchInterval: false as const,
      queryFn: async () => {
        // As few as any search of groups asks for; where more hold the name, none is shown.
        const found = (await answered(operator(project).GET("/v1/groups", { params: { query: { q: group, limit: 20 } } }))).groups;
        return found.find((each) => each.name === group)?.devices.length ?? null;
      },
    })),
  });
  return new Map(groups.map((group, at) => [group, read[at]?.data]));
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
  const sizes = useGroupSizes(Object.keys(flag.settings.groups), project, readsDevices);
  const all = flag.settings.all_devices;
  const share = percentOf(all);

  return (
    <ol aria-label="Targeting rules">
      <Step
        number={number()}
        title="Closed as dropped"
        muted={!dropped}
        aside={dropped ? <Badge kind="crit">Off for every device</Badge> : <Unused />}
      />

      <Step
        number={number()}
        title="Disabled"
        muted={!disabled || dropped}
        aside={disabled && !dropped ? <Badge kind="crit">Off for every device</Badge> : <Unused />}
      >
        {!disabled && !dropped && (
          <Note>Disabling turns the flag off on every device, whatever the rules below say, until someone enables it.</Note>
        )}
        {disabled && (
          <Note>
            Disabled by {disabled.by}, <span title={utc(disabled.at)}>{ago(disabled.at)}</span>. The rules below are not reached until the
            flag is enabled.
          </Note>
        )}
      </Step>

      <Step
        number={number()}
        title="Unsupported devices"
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
        {!limits && !dropped && <Note>No limits are set, so the flag works on every firmware version and hardware revision.</Note>}
        {limits && (
          <>
            <dl className="mt-1 grid grid-cols-[auto_1fr] gap-x-4 text-xs">
              {hardware.length > 0 && (
                <>
                  <dt className="text-ink-muted">Hardware</dt>
                  <dd>{hardware.join(", ")}</dd>
                </>
              )}
              {firmware.length > 0 && (
                <>
                  <dt className="text-ink-muted">Firmware</dt>
                  <dd>{firmware.map(limitWords).join(", ")}</dd>
                </>
              )}
            </dl>
            <Note>The flag's code works on these only. Any other device runs with it off, whatever the rules below say.</Note>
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
              Frozen by {frozen.by}, <span title={utc(frozen.at)}>{ago(frozen.at)}</span>. The rules below are not used until the flag is
              unfrozen, and changing them does nothing until then.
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
          const size = sizes.get(group);
          const percent = value.endsWith("%") ? percentOf(value) : undefined;
          const partial = percent !== undefined && percent > 0 && percent < 100;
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
              about={partial ? "the rest of the group off" : size === undefined || size === null ? undefined : `${count(size)} ${devicesWord(size)} in the group`}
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
              offer="Change the share of all devices"
              aria-label={`Change the share of all devices, now ${share}%`}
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
