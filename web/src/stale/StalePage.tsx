/** The stale flags: each flag measured against what the person counts as stale, which the
 * URL holds and this browser keeps for the next visit (design/lifecycle.md, "Stale report"). */
import { keepPreviousData, useQuery } from "@tanstack/react-query";
import { Link, useNavigate, useSearch } from "@tanstack/react-router";
import { useEffect, useId, useRef } from "react";

import { answered, operator } from "../api/client.ts";
import { inline } from "../components/form.tsx";
import { PageHeader } from "../components/page-heading.tsx";
import { Badge } from "../components/ui/badge.tsx";
import { Knob, SWITCH } from "../flags/cells.tsx";
import { Table, TableCell, TableHead } from "../components/ui/table.tsx";
import { CLOSED } from "../flags/lifecycle.ts";
import { cn } from "../lib/cn.ts";
import { count } from "../lib/count.ts";
import { may, useSession } from "../lib/person.ts";
import { utc } from "../lib/time.ts";
import { useTyped } from "../lib/typed.ts";
import {
  CRITERIA,
  isDefined,
  keep,
  reasons,
  recalled,
  staleQuery,
  staleSearch,
  versionsOf,
  wrong,
  type Criterion,
  type StaleFlag,
  type StaleSearch,
} from "./criteria.ts";

/** One criterion: its words around the box that takes it. It is measured once typing rests. */
function Measure(props: {
  before: string;
  after?: string;
  value: string | undefined;
  onGive: (value: string | undefined) => void;
  most?: number;
  version?: boolean;
  /** What is wrong with the value, if anything. */
  wrong: string | undefined;
}) {
  const { before, after, value, onGive, most, version = false, wrong } = props;
  const [typed, setTyped] = useTyped(value, onGive);
  const said = useId();
  const box = version ? { placeholder: "1.5.0", spellCheck: false } : { type: "number", min: 0, max: most, step: 1 };
  return (
    <div>
      <label className="flex items-center gap-1.5 whitespace-nowrap">
        {before}
        <input
          autoComplete="off"
          {...box}
          aria-invalid={wrong !== undefined}
          aria-describedby={wrong && said}
          className={cn(inline, version ? "w-24" : "w-18")}
          value={typed}
          onChange={(event) => setTyped(event.target.value)}
        />
        {after}
      </label>
      {wrong && (
        <p id={said} role="alert" className="mt-1 text-xs text-crit">
          {wrong}
        </p>
      )}
    </div>
  );
}

const GROUPS: { legend: string; of: { name: Criterion; before: string; after?: string; most?: number; version?: boolean }[] }[] = [
  {
    legend: "Age",
    of: [
      { name: "active", before: "Active for", after: "days" },
      { name: "kept", before: "Closed as kept for", after: "days" },
      { name: "dropped", before: "Closed as dropped for", after: "days" },
    ],
  },
  {
    legend: "Devices that have it on",
    of: [
      { name: "least", before: "At least", after: "%", most: 100 },
      { name: "most", before: "At most", after: "%", most: 100 },
    ],
  },
  { legend: "Firmware", of: [{ name: "version", before: "Not in version", after: "or later", version: true }] },
];

function FlagRow({ flag, search }: { flag: StaleFlag; search: StaleSearch }) {
  const state = flag.state;
  const versions = versionsOf(flag);
  return (
    <tr className="hover:bg-surface-hover">
      <TableCell>
        <Link
          to="/flags/$name"
          params={{ name: flag.name }}
          search={{ project: search.project }}
          title={flag.name}
          className="block truncate font-semibold no-underline hover:underline"
        >
          {flag.name}
        </Link>
      </TableCell>
      <TableCell>
        {state === "active" ? "Active" : <Badge kind={state === "kept" ? "good" : "neutral"}>{CLOSED[state]}</Badge>}
      </TableCell>
      <TableCell title={`since ${utc(flag.state_since)}`} className="tabular-nums">
        {count(flag.age_days)} {flag.age_days === 1 ? "day" : "days"}
      </TableCell>
      <TableCell className="tabular-nums">
        {flag.on_percent === null ? (
          <span className="text-ink-muted">—</span>
        ) : (
          <>
            {flag.on_percent}%{" "}
            <span className="text-xs text-ink-muted">
              {count(flag.on)} of {count(flag.declaring)}
            </span>
          </>
        )}
      </TableCell>
      <TableCell>
        <span className="block truncate text-xs text-ink-muted" title={versions}>
          {versions || "None"}
        </span>
      </TableCell>
      <TableCell>
        <span className="flex flex-wrap gap-1">
          {flag.stale.length === 0 && <span className="text-ink-muted">—</span>}
          {reasons(flag, search).map((reason) => (
            <Badge key={reason} kind="warn">
              {reason}
            </Badge>
          ))}
        </span>
      </TableCell>
    </tr>
  );
}

const HEADS = ["Flag", "State", "In it for", "On", "In firmware", "Stale"];

/** The flags as they were measured by `search`: the stale ones, or every one. It is dimmed
 * while they are `measuring` anew. */
function Report(props: { flags: StaleFlag[]; search: StaleSearch; measuring: boolean; show: (all: boolean) => void }) {
  const { flags, search, measuring, show } = props;
  const stale = flags.filter((flag) => flag.stale.length > 0);
  const all = search.show === "all";
  const listed = all ? flags : stale;
  return (
    <section aria-label="Report" aria-busy={measuring} className={cn("rounded-lg border border-line bg-surface", measuring && "opacity-50")}>
      {listed.length === 0 ? (
        <p className="border-b border-line px-3 py-4">{flags.length === 0 ? "No flags yet." : "No flag is stale by this."}</p>
      ) : (
        <Table aria-label="Flags" className="min-w-[56rem]">
          <colgroup>
            <col />
            <col width="13%" />
            <col width="10%" />
            <col width="13%" />
            <col width="20%" />
            <col width="24%" />
          </colgroup>
          <thead>
            <tr>
              {HEADS.map((head) => (
                <TableHead key={head} scope="col">
                  {head}
                </TableHead>
              ))}
            </tr>
          </thead>
          <tbody>
            {listed.map((flag) => (
              <FlagRow key={flag.name} flag={flag} search={search} />
            ))}
          </tbody>
        </Table>
      )}
      <div className="flex min-h-12 flex-wrap items-center gap-2 px-3 py-2">
        <span role="status" className="mr-auto text-xs text-ink-muted">
          {`${count(stale.length)} of ${count(flags.length)} ${flags.length === 1 ? "flag is" : "flags are"} stale`}
        </span>
        <label className="flex cursor-pointer items-center gap-2 text-xs">
          <button type="button" role="switch" aria-checked={all} className={SWITCH} onClick={() => show(!all)}>
            <Knob on={all} />
          </button>
          Show every flag
        </label>
      </div>
    </section>
  );
}

export function StalePage() {
  const search = staleSearch(useSearch({ strict: false }));
  const { project } = search;
  const navigate = useNavigate();
  const { data: session } = useSession(project);
  const reads = may(session, "devices.read");
  const usable = CRITERIA.every((name) => !wrong(name, search[name]));
  const asked = isDefined(search);
  // Which flags are shown is no criterion, so it measures nothing again.
  const criteria = { ...search, show: undefined };
  const report = useQuery({
    queryKey: ["stale", criteria],
    enabled: reads && usable && asked,
    // With what they were measured by, since they stay in view until the next answer.
    queryFn: async () => ({
      criteria,
      flags: (await answered(operator(project).GET("/v1/stale-flags", { params: { query: staleQuery(criteria) } }))).flags,
    }),
    placeholderData: keepPreviousData,
    // It measures the whole fleet, so only a person asking for it makes it.
    refetchInterval: false,
    refetchOnWindowFocus: false,
  });
  // What the URL asks for when this runs, so that two criteria given at once are both kept.
  const ask = (changes: StaleSearch) =>
    void navigate({ to: ".", search: (current: Record<string, unknown>) => ({ ...staleSearch(current), ...changes }), replace: true });
  // A page opened with no criteria takes those last given in its project, once.
  const recalledFor = useRef<string>(undefined);
  const given = JSON.stringify(CRITERIA.map((name) => search[name] ?? null));
  useEffect(() => {
    if (recalledFor.current !== (project ?? "")) {
      recalledFor.current = project ?? "";
      const last = asked ? undefined : recalled(localStorage, project);
      if (last) {
        ask(last);
        return;
      }
    }
    keep(localStorage, search);
    // Only what is kept is heard: the criteria and the project.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [project, given]);
  return (
    <>
      <PageHeader title="Stale flags" />
      {session && !reads && <p>You can't see stale flags.</p>}
      {reads && (
        <>
          <form aria-label="What counts as stale" className="rounded-lg border border-line bg-surface px-4 py-3" onSubmit={(event) => event.preventDefault()}>
            <p className="mb-2 text-ink-muted">A flag is stale when it meets any of these.</p>
            <div className="flex flex-wrap gap-x-8 gap-y-3">
              {GROUPS.map(({ legend, of }) => (
                <fieldset key={legend} className="min-w-0">
                  <legend className="mb-1 text-xs text-ink-muted">{legend}</legend>
                  <div className="flex flex-wrap gap-x-5 gap-y-2">
                    {of.map(({ name, ...words }) => (
                      <Measure key={name} {...words} value={search[name]} wrong={wrong(name, search[name])} onGive={(value) => ask({ [name]: value })} />
                    ))}
                  </div>
                </fieldset>
              ))}
            </div>
          </form>
          {!asked && <p className="text-ink-muted">Enter a criterion to list the flags that meet it. IoF has none of its own.</p>}
          {/* A criterion that is wrong measures nothing, so nothing is listed under it. */}
          {asked && usable && report.isError && <p role="alert">{report.error.message}</p>}
          {asked && usable && report.isPending && <p>Loading…</p>}
          {asked && usable && report.data && !report.isError && (
            <Report
              flags={report.data.flags}
              search={{ ...report.data.criteria, show: search.show }}
              measuring={report.isPlaceholderData}
              show={(all) => ask({ show: all ? "all" : undefined })}
            />
          )}
        </>
      )}
    </>
  );
}
