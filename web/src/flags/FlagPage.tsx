/** One flag: its state across its devices, the rules that decide what a device gets, and
 * its changes (design/ui.md, "A flag's page"). */
import { useInfiniteQuery, useQuery } from "@tanstack/react-query";
import { Link, useParams, useSearch } from "@tanstack/react-router";
import { useState } from "react";

import { operator, readSession, refusal, type Session } from "../api/client.ts";
import { PageHeading } from "../components/page-heading.tsx";
import { Badge } from "../components/ui/badge.tsx";
import { Button } from "../components/ui/button.tsx";
import { ago } from "../lib/ago.ts";
import { utc } from "../lib/time.ts";
import { CloseFlag, ClosedBanner, Reopen } from "./close.tsx";
import { count, HealthBar, healthParts, useStatus, type DeviceCounts } from "./cells.tsx";
import { rolledOut, status, type Flag } from "./describe.ts";
import { AddTarget, Confirm, devicesWord, Retry, Rollout, SettingChange } from "./dialogs.tsx";
import { did } from "./history.ts";
import { CLOSED, lifecycleOf } from "./lifecycle.ts";
import { DeleteFlag } from "./remove.tsx";
import { Rules, type Ask, type May } from "./rules.tsx";
import { flagsSearch } from "./search.ts";

/** How often a visible page reads what it shows again (design/ui.md, "Keeping pages current"). */
const REFRESH_MS = 10_000;

const TAGS = { Disabled: "crit", "Rolling out": "warn", On: "good", Off: "neutral" } as const;

function permissions(flag: Flag, session: Session): May {
  // Some people change only the flags they own. A closed flag takes no change of setting,
  // and one closed as dropped no disabling or retry either.
  const lifecycle = lifecycleOf(flag.state);
  const mine = !session.own_flags || flag.owned;
  const has = (permission: string) => mine && lifecycle !== "dropped" && session.permissions.includes(permission);
  const sets = (permission: string) => lifecycle === "active" && has(permission);
  const unlimited = session.groups === null;
  return {
    disable: has("flags.kill") && unlimited,
    setAll: sets("flags.set-all") && unlimited,
    setGroup: (group) => sets("flags.set") && (session.groups?.includes(group) ?? true),
    addGroup: sets("flags.set"),
    setDevice: sets("flags.set"),
    retry: has("flags.retry"),
  };
}

/** The flag's state across its devices: one bar, a count of each and why devices reverted. */
function HealthCard({ counts, dropped }: { counts: DeviceCounts; dropped: boolean }) {
  // A dropped flag is on for no device, yet some may not have checked in to turn it off.
  const headline = dropped ? counts.confirmed + counts.on_trial : counts.on_for;
  const { reset, failure, lost_contact, devices } = counts.reverted;
  const reasons = [
    { words: "Reset", devices: reset },
    { words: "Failed its check", devices: failure },
    { words: "Lost contact", devices: lost_contact },
  ].filter((reason) => reason.devices > 0);
  return (
    <section aria-label="Device health" className="rounded-lg border border-line bg-surface px-4 py-3.5">
      <p className="mb-2">
        <b className="text-lg font-semibold tabular-nums">{count.format(headline)}</b>{" "}
        <span className="text-ink-muted">
          {devicesWord(headline)}{" "}
          {dropped ? "last reported it on, and turn it off at their next check-in" : "this flag is on for"}
        </span>
      </p>
      <HealthBar data={counts} big />
      <ul className="mt-2.5 flex flex-wrap gap-x-[22px] gap-y-1">
        {healthParts(counts).map((part) => (
          <li key={part.words} className="flex items-center gap-[7px]">
            <i aria-hidden="true" className={`size-2.5 rounded-sm ${part.colour}`} />
            <span className="text-ink-muted">{part.label}</span>
            <b className="font-semibold tabular-nums">{count.format(part.devices)}</b>
          </li>
        ))}
      </ul>
      {devices > 0 && reasons.length > 0 && (
        <p className="mt-2 text-xs text-ink-muted">
          Why devices reverted it: {reasons.map((reason) => `${reason.words} ${count.format(reason.devices)}`).join(" · ")}
        </p>
      )}
    </section>
  );
}

function History({ flag, project }: { flag: Flag; project: string | undefined }) {
  const pages = useInfiniteQuery({
    queryKey: ["history", project, flag.name],
    refetchInterval: REFRESH_MS,
    initialPageParam: undefined as string | undefined,
    queryFn: async ({ pageParam }) => {
      const { data, error, response } = await operator(project).GET("/v1/change-log", {
        params: { query: { flag: flag.name, sort: "-id", limit: 20, cursor: pageParam } },
      });
      if (!data) throw refusal(response.status, error);
      return data;
    },
    getNextPageParam: (page) => page.next_cursor,
  });
  const owner = (kind: string, id: number) => flag.owners.find((each) => each.kind === kind && each.id === id)?.name;
  const entries = pages.data?.pages.flatMap((page) => page.entries) ?? [];
  return (
    <>
      <div className="rounded-lg border border-line bg-surface">
        {pages.isPending && <p className="px-4 py-2.5">Loading…</p>}
        {pages.isError && <p role="alert" className="px-4 py-2.5">{pages.error.message}</p>}
        {pages.data && entries.length === 0 && <p className="px-4 py-2.5">No changes yet.</p>}
        <ol>
          {entries.map((entry) => (
            <li key={entry.id} className="flex items-baseline gap-2.5 border-b border-line px-4 py-2 last:border-b-0">
              <span className="mr-auto break-words">
                <b className="font-semibold">{entry.by}</b> {did(entry, owner)}
              </span>
              <time dateTime={new Date(entry.at).toISOString()} title={utc(entry.at)} className="text-xs whitespace-nowrap text-ink-muted">
                {ago(entry.at)}
              </time>
            </li>
          ))}
        </ol>
      </div>
      {pages.hasNextPage && (
        <Button className="self-start" disabled={pages.isFetchingNextPage} onClick={() => void pages.fetchNextPage()}>
          Show older changes
        </Button>
      )}
    </>
  );
}

export function FlagPage() {
  const { project } = flagsSearch(useSearch({ strict: false }));
  const { name = "" } = useParams({ strict: false });
  const [asked, setAsked] = useState<Ask>();
  // Which dialog was asked for, not only that one was: the flag is read again, in its new
  // state, before the dialog that moved it has closed.
  const [moving, setMoving] = useState<"close" | "reopen">();
  const [deleting, setDeleting] = useState(false);

  const session = useQuery({ queryKey: ["session", project], queryFn: () => readSession(project) });
  const read = useQuery({
    queryKey: ["flag", project, name],
    refetchInterval: REFRESH_MS,
    queryFn: async () => {
      const { data, error, response } = await operator(project).GET("/v1/flags/{name}", { params: { path: { name } } });
      if (!data) throw refusal(response.status, error);
      return data;
    },
  });
  const readsDevices = session.data?.permissions.includes("devices.read") ?? false;
  const counts = useStatus(name, project, { enabled: readsDevices, refetchInterval: REFRESH_MS });
  const groups = useQuery({
    queryKey: ["groups", project],
    queryFn: async () => (await operator(project).GET("/v1/groups")).data?.groups ?? null,
  });

  const crumbs = (
    <nav aria-label="Breadcrumb" className="flex items-baseline gap-1.5 font-mono text-xs">
      <Link to="/flags" search={{ project }} className="font-sans no-underline hover:underline">
        Flags
      </Link>
      <span className="text-ink-muted">/ {name}</span>
    </nav>
  );
  const flag = read.data;
  if (!flag || !session.data) {
    return (
      <>
        {crumbs}
        {read.isError ? <p role="alert">{read.error.message}</p> : <p>Loading…</p>}
      </>
    );
  }

  const may = permissions(flag, session.data);
  // A flag is closed with the permission to delete one, by someone not limited to groups.
  // Closing as kept and reopening can turn it on, so they need flags.set-all too.
  const lifecycle = lifecycleOf(flag.state);
  const closes =
    session.data.groups === null &&
    (!session.data.own_flags || flag.owned) &&
    session.data.permissions.includes("flags.delete");
  const setsAll = session.data.permissions.includes("flags.set-all");
  // One permission does for both until the server has one for closing (design/roles.md).
  const deletes = closes;
  const word = status(flag);
  const context = { project, csrf: session.data.csrf, onClose: () => setAsked(undefined) };
  // A person limited to groups may give a setting to those groups only.
  const limitedTo = session.data.groups;
  const offered = groups.data?.filter((group) => limitedTo?.includes(group.name) ?? true);

  return (
    <>
      {crumbs}
      <header className="-mt-1 flex flex-col gap-1">
        <div className="flex flex-wrap items-center gap-2.5">
          <PageHeading title={flag.name} />
          {lifecycle !== "active" && <Badge kind={lifecycle === "kept" ? "good" : "neutral"}>{CLOSED[lifecycle]}</Badge>}
          {rolledOut(flag, counts.data) ? (
            <Badge kind="good">Rolled out</Badge>
          ) : (
            (lifecycle === "active" || word === "Disabled") && <Badge kind={TAGS[word]}>{word}</Badge>
          )}
          <span className="mr-auto" />
          {closes && lifecycle === "active" && <Button onClick={() => setMoving("close")}>Close</Button>}
          {closes && setsAll && lifecycle !== "active" && <Button onClick={() => setMoving("reopen")}>Reopen</Button>}
          {may.disable && (
            <Button variant={flag.killed ? "secondary" : "warning"} onClick={() => setAsked({ kind: "switch", change: flag.killed ? "enable" : "disable" })}>
              {flag.killed ? "Enable" : "Disable"}
            </Button>
          )}
        </div>
        {flag.description && <p>{flag.description}</p>}
        <p className="flex flex-wrap gap-x-4 text-xs text-ink-muted">
          {lifecycle === "active" && <span title={`since ${utc(flag.state_since)}`}>Lifecycle: active</span>}
          <span>
            {flag.owners.length === 1 ? "Owner" : "Owners"}: {flag.owners.map((owner) => owner.name).join(", ") || "none"}
          </span>
          <span title={utc(flag.created_at)}>Created {ago(flag.created_at)}</span>
        </p>
      </header>

      {lifecycle !== "active" && (
        <ClosedBanner flag={flag} outcome={lifecycle} counts={counts.data} project={project} readsDevices={readsDevices} />
      )}

      {counts.data && <HealthCard counts={counts.data} dropped={lifecycle === "dropped"} />}
      {counts.isError && <p role="alert">{counts.error.message}</p>}

      <div>
        <h2 className="mt-2.5 text-[15px] font-semibold">Targeting rules</h2>
        <p className="text-xs text-ink-muted">
          {lifecycle === "active"
            ? "The first rule that matches a device decides."
            : "The flag is closed, so its settings are not used. They are kept, and come back if it is reopened."}
        </p>
      </div>
      <Rules
        flag={flag}
        project={project}
        counts={counts.data}
        groups={groups.data ?? undefined}
        may={may}
        readsDevices={readsDevices}
        ask={setAsked}
      />

      {session.data.permissions.includes("change-log.read") && (
        <>
          <h2 className="mt-2.5 text-[15px] font-semibold">History</h2>
          <History flag={flag} project={project} />
        </>
      )}

      {deletes && (
        <section aria-label="Delete" className="mt-8 flex flex-wrap items-center gap-3 border-t border-line pt-3">
          <p className="mr-auto text-xs text-ink-muted">
            Made this flag by mistake? To finish with a flag, close it instead of deleting it.
          </p>
          <button
            type="button"
            onClick={() => setDeleting(true)}
            className="cursor-pointer text-xs text-ink-muted underline hover:text-crit"
          >
            Delete
          </button>
        </section>
      )}
      {deleting && (
        <DeleteFlag
          {...context}
          name={flag.name}
          dropped={lifecycle === "dropped"}
          counts={counts.data}
          readsDevices={readsDevices}
          closeInstead={
            lifecycle === "active"
              ? () => {
                  setDeleting(false);
                  setMoving("close");
                }
              : undefined
          }
          onClose={() => setDeleting(false)}
        />
      )}

      {asked?.kind === "switch" && <Confirm {...context} flag={flag} change={asked.change} />}
      {asked?.kind === "set" && <SettingChange {...context} flag={flag.name} target={asked.target} value={asked.value} />}
      {asked?.kind === "rollout" && <Rollout {...context} flag={flag} group={asked.group} />}
      {asked?.kind === "retry" && <Retry {...context} flag={flag.name} device={asked.device} />}
      {asked?.kind === "add" && (
        <AddTarget
          {...context}
          flag={flag.name}
          kind={asked.add}
          taken={Object.keys(asked.add === "group" ? flag.settings.groups : flag.settings.devices)}
          groups={offered}
        />
      )}
      {moving === "close" && (
        <CloseFlag {...context} flag={flag} readsDevices={readsDevices} mayKeep={setsAll} onClose={() => setMoving(undefined)} />
      )}
      {moving === "reopen" && (
        <Reopen
          {...context}
          flag={flag}
          outcome={lifecycle === "dropped" ? "dropped" : "kept"}
          readsDevices={readsDevices}
          onClose={() => setMoving(undefined)}
        />
      )}
    </>
  );
}
