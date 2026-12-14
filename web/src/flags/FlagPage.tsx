/** One flag: its state across its devices, the rules that decide what a device gets, and
 * its changes (design/ui.md, "A flag's page"). */
import { useInfiniteQuery, useQuery } from "@tanstack/react-query";
import { Link, useParams, useSearch } from "@tanstack/react-router";
import { useState } from "react";

import { answered, operator, type Session } from "../api/client.ts";
import { Said } from "../change-log/Said.tsx";
import { Ago } from "../components/ago.tsx";
import { ChangeButton } from "../components/change-button.tsx";
import { Breadcrumb, PageHeading, SectionHeading } from "../components/page-heading.tsx";
import { Badge } from "../components/ui/badge.tsx";
import { Button } from "../components/ui/button.tsx";
import { ago } from "../lib/ago.ts";
import { count, devicesWord } from "../lib/count.ts";
import { mayEverywhere, useSession } from "../lib/person.ts";
import { utc } from "../lib/time.ts";
import { CloseFlag, ClosedBanner, Reopen } from "./close.tsx";
import { HealthBar, healthParts, useStatus, type DeviceCounts } from "./cells.tsx";
import { rolledOut, status, type Flag } from "./describe.ts";
import { AddTarget, Confirm, Retry, Rollout, SettingChange } from "./dialogs.tsx";
import { flagQuery } from "./editing.tsx";
import { Fields, SetFields } from "./fields.tsx";
import { CLOSED, lifecycleOf } from "./lifecycle.ts";
import { SetLimits } from "./limits-dialog.tsx";
import { AddOwner, Owners, RemoveOwner } from "./owners.tsx";
import { DeleteFlag } from "./remove.tsx";
import { Rules, type Ask, type May } from "./rules.tsx";
import { flagsSearch } from "./search.ts";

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
    disable: has("flags.disable") && unlimited,
    limits: has("flags.limits") && unlimited,
    setAll: sets("flags.set-all") && unlimited,
    setGroup: (group) => sets("flags.set") && (session.groups?.includes(group) ?? true),
    addGroup: sets("flags.set"),
    setDevice: sets("flags.set"),
    retry: has("flags.retry"),
  };
}

/** The flag's state across its devices: what the rules decide now, then what the devices last
 * reported, as one bar and a count of each, and why devices reverted it. */
function HealthCard({ counts }: { counts: DeviceCounts }) {
  const { on_for, turning_off } = counts;
  const reported = counts.confirmed + counts.on_trial;
  const { reset, failure, lost_contact, devices } = counts.reverted;
  const reasons = [
    { words: "Reset", devices: reset },
    { words: "Failed its check", devices: failure },
    { words: "Lost contact", devices: lost_contact },
    // A report need not say why.
    { words: "No reason given", devices: devices - reset - failure - lost_contact },
  ].filter((reason) => reason.devices > 0);
  return (
    <section aria-label="Device health" className="rounded-lg border border-line bg-surface px-4 py-3.5">
      <p className="text-ink-muted">
        The rules turn it on for <b className="font-semibold tabular-nums text-ink">{count(on_for)}</b> {devicesWord(on_for)}.
      </p>
      <p className="mb-2">
        <b className="text-lg font-semibold tabular-nums">{count(reported)}</b>{" "}
        <span className="text-ink-muted">{devicesWord(reported)} last reported it on.</span>
      </p>
      <HealthBar data={counts} big />
      <ul className="mt-2.5 flex flex-wrap gap-x-[22px] gap-y-1">
        {healthParts(counts).map((part) => (
          <li key={part.words} className="flex items-center gap-[7px]">
            <i aria-hidden="true" className={`size-2.5 rounded-sm ${part.colour}`} />
            <span className="text-ink-muted">{part.label}</span>
            <b className="font-semibold tabular-nums">{count(part.devices)}</b>
          </li>
        ))}
      </ul>
      {turning_off > 0 && (
        <p className="mt-2 text-xs text-ink-muted">
          {count(turning_off)} {devicesWord(turning_off)} the rules now turn off still {turning_off === 1 ? "runs" : "run"} it, until the next check-in.
        </p>
      )}
      {reasons.length > 0 && (
        <p className="mt-2 text-xs text-ink-muted">
          Why devices reverted it: {reasons.map((reason) => `${reason.words} ${count(reason.devices)}`).join(" · ")}
        </p>
      )}
    </section>
  );
}

function History({ flag, project }: { flag: Flag; project: string | undefined }) {
  const pages = useInfiniteQuery({
    queryKey: ["history", project, flag.name],
    initialPageParam: undefined as string | undefined,
    queryFn: ({ pageParam }) =>
      answered(
        operator(project).GET("/v1/change-log", { params: { query: { flag: flag.name, sort: "-id", limit: 20, cursor: pageParam } } }),
      ),
    getNextPageParam: (page) => page.next_cursor,
  });
  const entries = pages.data?.pages.flatMap((page) => page.entries) ?? [];
  return (
    <>
      <div className="rounded-lg border border-line bg-surface">
        {pages.isPending && <p className="px-4 py-2.5">Loading…</p>}
        {pages.isError && <p role="alert" className="px-4 py-2.5">{pages.error.message}</p>}
        {pages.data && entries.length === 0 && <p className="px-4 py-2.5">No changes yet.</p>}
        <ol aria-label="History">
          {entries.map((entry) => (
            <li key={entry.id} className="flex items-baseline gap-2.5 border-b border-line px-4 py-2 last:border-b-0">
              <span className="mr-auto break-words">
                <b className="font-semibold">{entry.by}</b> <Said entry={entry} project={project} within={flag.name} />
              </span>
              <Ago at={entry.at} />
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

  const session = useSession(project);
  const read = useQuery(flagQuery(name, project));
  const readsDevices = session.data?.permissions.includes("devices.read") ?? false;
  const counts = useStatus(name, project, { enabled: readsDevices });

  const crumbs = <Breadcrumb to="/flags" list="Flags" name={name} project={project} />;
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
  // Who owns a flag and what describes it can change once it is closed, however it was.
  const describes = (permission: string) => mayEverywhere(session.data, permission) && (!session.data.own_flags || flag.owned);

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
          {closes && lifecycle === "active" && (
            <ChangeButton offer="Close" onClick={() => setMoving("close")}>
              Close
            </ChangeButton>
          )}
          {closes && setsAll && lifecycle !== "active" && (
            <ChangeButton offer="Reopen" onClick={() => setMoving("reopen")}>
              Reopen
            </ChangeButton>
          )}
          {may.disable && (
            <ChangeButton
              offer={flag.disabled ? "Enable" : "Disable"}
              variant={flag.disabled ? "secondary" : "warning"}
              onClick={() => setAsked({ kind: "switch", change: flag.disabled ? "enable" : "disable" })}
            >
              {flag.disabled ? "Enable" : "Disable"}
            </ChangeButton>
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

      {/* What was last read stays, and so does a change under way, when reading it again fails. */}
      {read.isError && <p role="alert">{read.error.message}</p>}
      {counts.data && <HealthCard counts={counts.data} />}
      {counts.isError && <p role="alert">{counts.error.message}</p>}

      <div>
        <SectionHeading>Targeting rules</SectionHeading>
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
        may={may}
        readsDevices={readsDevices}
        ask={setAsked}
      />

      <div className="grid items-start gap-x-4 gap-y-3 lg:grid-cols-2">
        <Owners
          flag={flag}
          changes={describes("flags.owners")}
          onAdd={() => setAsked({ kind: "add-owner" })}
          onRemove={(owner) => setAsked({ kind: "remove-owner", owner })}
        />
        <Fields flag={flag} onEdit={describes("flags.create") ? () => setAsked({ kind: "fields" }) : undefined} />
      </div>

      {mayEverywhere(session.data, "change-log.read") && (
        <>
          <div className="flex items-end gap-2.5">
            <div className="mr-auto">
              <SectionHeading>History</SectionHeading>
            </div>
            <Link to="/change-log" search={{ project, flag: flag.name }} className="text-xs no-underline hover:underline">
              Open in the change log
            </Link>
          </div>
          <History flag={flag} project={project} />
        </>
      )}

      {deletes && (
        <section aria-label="Delete" className="mt-8 flex flex-wrap items-center gap-3 border-t border-line pt-3">
          <p className="mr-auto text-xs text-ink-muted">
            Made this flag by mistake? To finish with a flag, close it instead of deleting it.
          </p>
          <ChangeButton
            plain
            offer="Delete"
            onClick={() => setDeleting(true)}
            className="cursor-pointer text-xs text-ink-muted underline hover:text-crit"
          >
            Delete
          </ChangeButton>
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
      {asked?.kind === "retry" && <Retry {...context} flag={flag.name} device={asked.device} asks={asked.asks} />}
      {asked?.kind === "add" && (
        <AddTarget
          {...context}
          flag={flag.name}
          kind={asked.add}
          taken={Object.keys(asked.add === "group" ? flag.settings.groups : flag.settings.devices)}
          reads={readsDevices}
        />
      )}
      {asked?.kind === "limits" && <SetLimits {...context} name={flag.name} />}
      {asked?.kind === "fields" && <SetFields {...context} name={flag.name} />}
      {asked?.kind === "add-owner" && <AddOwner {...context} flag={flag} session={session.data} />}
      {asked?.kind === "remove-owner" && <RemoveOwner {...context} flag={flag} owner={asked.owner} />}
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
