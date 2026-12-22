/** The rollout schedules: each with its state, its steps and why it waits. It is offered only
 * where the rollout schedules plugin is on (IOF-210, IOF-213, IOF-230). */
import { useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { useState } from "react";

import { answered, type Session } from "../api/client.ts";
import { Ago } from "../components/ago.tsx";
import { ChangeButton } from "../components/change-button.tsx";
import { PageHeader } from "../components/page-heading.tsx";
import { RowMenu } from "../components/row-menu.tsx";
import { Badge } from "../components/ui/badge.tsx";
import { Button } from "../components/ui/button.tsx";
import { Table, TableCell, TableHead } from "../components/ui/table.tsx";
import { flagQuery } from "../flags/editing.tsx";
import { cn } from "../lib/cn.ts";
import { may, useSession } from "../lib/person.ts";
import { useProject } from "../lib/project.ts";
import { ChangeSchedule, CreateSchedule, type Change } from "./dialogs.tsx";
import { act, barred, duration, isLive, liveFirst, rule, STATES, why, type Schedule } from "./schedule.ts";

export type Ask = (schedule: Schedule, change: Change) => void;

/** Whether the person's level lets them set the schedule's flag where the schedule does. */
const maySet = (session: Session, { group }: Schedule) => may(session, group === null ? "flags.set-all" : "flags.set");

/** The schedule's steps in order, with the one it is at. */
export function Steps({ schedule }: { schedule: Schedule }) {
  return (
    <ol aria-label="Steps" className="flex flex-wrap items-center gap-1 text-xs tabular-nums">
      {schedule.steps.map(({ percent, wait_seconds: wait }, at) => {
        const current = at + 1 === schedule.step;
        return (
          <li
            key={at}
            aria-current={current ? "step" : undefined}
            title={`Step ${at + 1}: ${percent}%, then waits ${duration(wait)}`}
            className="flex items-center gap-1"
          >
            {at > 0 && (
              <span aria-hidden="true" className="text-ink-muted">
                →
              </span>
            )}
            <span
              className={cn(
                "rounded border px-1.5",
                current
                  ? "border-primary bg-primary font-medium text-on-primary"
                  : at + 1 < schedule.step
                    ? "border-line text-ink"
                    : "border-line text-ink-muted",
              )}
            >
              {percent}%
            </span>
          </li>
        );
      })}
    </ol>
  );
}

/** Pause or Resume as a button, and Edit and Stop in the row's menu, for whoever may set the flag for
 * whom the schedule is for. A flag that holds its schedule back, such as a frozen one, is
 * offered no Resume, which the plugin would refuse. */
export function Moves({ schedule, session, project, ask }: { schedule: Schedule; session: Session; project: string | undefined; ask: Ask }) {
  const sets = maySet(session, schedule);
  // A member changes only the flags they own, and a paused schedule resumes only on a flag
  // that may take a step, which the flag says.
  const member = session.level === "member";
  const paused = schedule.state === "paused";
  const flag = useQuery({
    ...flagQuery(schedule.flag, project),
    enabled: sets && (member || paused),
  });
  if (!sets || (member && !flag.data?.owned)) return null;
  const held = !flag.data || barred(flag.data) !== undefined;
  const of = schedule.group === null ? schedule.flag : `${schedule.flag} for group ${schedule.group}`;
  return (
    <span className="flex items-center justify-end gap-1.5">
      {schedule.state === "running" && (
        <ChangeButton offer="Pause schedule" of={of} onClick={() => ask(schedule, "pause")}>
          Pause
        </ChangeButton>
      )}
      {paused && !held && (
        <ChangeButton offer="Resume schedule" of={of} onClick={() => ask(schedule, "resume")}>
          Resume
        </ChangeButton>
      )}
      {/* The rest of the schedule's changes are behind one button, as a table row's are. */}
      <RowMenu
        of={of}
        changes={[
          { label: "Edit schedule", onSelect: () => ask(schedule, "edit") },
          { label: "Stop schedule", danger: true, onSelect: () => ask(schedule, "stop") },
        ]}
      />
    </span>
  );
}

function Row({ schedule, session, project, ask }: { schedule: Schedule; session: Session; project: string | undefined; ask: Ask }) {
  const { flag, group, state, step, steps, since } = schedule;
  const { words, kind } = STATES[state];
  const wait = steps[step - 1]?.wait_seconds ?? 0;
  return (
    <tr className="hover:bg-surface-hover">
      <TableCell>
        <Link to="/flags/$name" params={{ name: flag }} search={{ project }} title={flag} className="block truncate font-semibold no-underline hover:underline">
          {flag}
        </Link>
        <span className="block truncate text-xs text-ink-muted">{group === null ? "All devices" : `Group ${group}`}</span>
      </TableCell>
      <TableCell>
        <Badge kind={kind}>{words}</Badge>
      </TableCell>
      <TableCell>
        <Steps schedule={schedule} />
        <span className="mt-1 block truncate text-xs text-ink-muted" title={rule(schedule)}>
          {rule(schedule)}
          {schedule.schedule_template && ` · from the schedule template ${schedule.schedule_template}`}
        </span>
      </TableCell>
      <TableCell>
        <span className="block text-xs [overflow-wrap:anywhere]">{why(schedule)}</span>
        <span className="block text-xs text-ink-muted">
          {isLive(schedule) ? (
            <>
              Step {step} of {steps.length}, which waits {duration(wait)}, since <Ago at={since} />
            </>
          ) : (
            `At step ${step} of ${steps.length}`
          )}
        </span>
      </TableCell>
      <TableCell>{isLive(schedule) && <Moves schedule={schedule} session={session} project={project} ask={ask} />}</TableCell>
    </tr>
  );
}

const HEADS = ["Flag", "State", "Steps", "Why"];

function List({ session, project, ask }: { session: Session; project: string | undefined; ask: Ask }) {
  const read = useQuery({
    queryKey: ["schedules", project],
    queryFn: () => answered(act<{ schedules: Schedule[] }>(project, session.csrf, "list", {})),
  });
  const schedules = read.data && liveFirst(read.data.schedules);
  return (
    <>
      {read.isError && <p role="alert">{read.error.message}</p>}
      {read.isPending && <p>Loading…</p>}
      {schedules?.length === 0 && (
        <p className="rounded-lg border border-line bg-surface px-3 py-4">
          No schedules yet. A schedule raises a flag's share of devices step by step, and waits for devices to confirm it.
        </p>
      )}
      {schedules && schedules.length > 0 && (
        <div className="rounded-lg border border-line bg-surface">
          <Table aria-label="Schedules" className="min-w-[60rem] [&_tr:last-child>td]:border-b-0">
            <colgroup>
              <col />
              <col width="90px" />
              <col width="28%" />
              <col width="32%" />
              <col width="170px" />
            </colgroup>
            <thead>
              <tr>
                {HEADS.map((head) => (
                  <TableHead key={head} scope="col">
                    {head}
                  </TableHead>
                ))}
                <TableHead scope="col">
                  <span className="sr-only">Changes</span>
                </TableHead>
              </tr>
            </thead>
            <tbody>
              {schedules.map((schedule) => (
                <Row key={`${schedule.flag} ${schedule.group ?? ""}`} schedule={schedule} session={session} project={project} ask={ask} />
              ))}
            </tbody>
          </Table>
        </div>
      )}
    </>
  );
}

export function SchedulesPage() {
  const project = useProject();
  const { data: session } = useSession(project);
  const [asked, setAsked] = useState<"create" | { schedule: Schedule; change: Change }>();
  const reads = may(session, "devices.read");
  const on = session?.schedules ?? false;
  if (!session) return <PageHeader title="Rollout schedules" />;
  const everywhere = may(session, "flags.set-all");
  const creates = on && (everywhere || may(session, "flags.set"));
  const close = () => setAsked(undefined);
  const context = { project, csrf: session.csrf, onClose: close };
  return (
    <>
      <PageHeader title="Rollout schedules">
        {on && reads && (
          <Button asChild variant="quiet">
            <Link to="/schedules/templates" search={{ project }} className="no-underline">
              Schedule templates
            </Link>
          </Button>
        )}
        {creates && (
          <ChangeButton offer="Create schedule" variant="primary" onClick={() => setAsked("create")}>
            Create
          </ChangeButton>
        )}
      </PageHeader>
      {!on && <p>Rollout schedules are not on in this project. A system admin turns on their plugin.</p>}
      {on &&
        (reads ? <List session={session} project={project} ask={(schedule, change) => setAsked({ schedule, change })} /> : <p>You can't see schedules.</p>)}
      {asked === "create" && <CreateSchedule {...context} everywhere={everywhere} reads={reads} />}
      {typeof asked === "object" && <ChangeSchedule {...context} {...asked} reads={reads} />}
    </>
  );
}
