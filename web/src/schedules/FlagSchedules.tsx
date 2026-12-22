/** A flag's rollout schedules on its page (design/ui.md, "A flag's page"): each running or
 * paused schedule, one for all devices and one for each group, with its steps and why it
 * waits, and Pause or Resume, and Edit and Stop, as the Rollout schedules page has them; and
 * Create.
 * The schedule template a new one starts from is picked in Create. */
import { useQuery } from "@tanstack/react-query";

import { answered, type Session } from "../api/client.ts";
import { ChangeButton } from "../components/change-button.tsx";
import { SectionHeading } from "../components/page-heading.tsx";
import { Badge } from "../components/ui/badge.tsx";
import type { Flag } from "../flags/describe.ts";
import { may } from "../lib/person.ts";
import { act, isLive, rule, STATES, why, type Schedule } from "./schedule.ts";
import { type Ask, Moves, Steps } from "./SchedulesPage.tsx";

/** `creates` is whether the person may create a schedule of the flag now. */
export function FlagSchedules(props: { flag: Flag; project: string | undefined; session: Session; creates: boolean; onCreate: () => void; ask: Ask }) {
  const { flag, project, session, creates, onCreate, ask } = props;
  const active = flag.state === "active";
  // The same read as the reach bar's, so the two show the same schedules.
  const read = useQuery({
    queryKey: ["schedules", project],
    enabled: session.schedules && may(session, "devices.read") && active,
    queryFn: () => answered(act<{ schedules: Schedule[] }>(project, session.csrf, "list", {})),
  });
  // A closed flag takes no schedule.
  if (!session.schedules || !active) return null;
  // The one for all devices first, then each group's by name.
  const live = (read.data?.schedules ?? [])
    .filter((each) => each.flag === flag.name && isLive(each))
    .sort((a, b) => (a.group ?? "").localeCompare(b.group ?? ""));
  return (
    <section aria-label="Schedules" className="flex flex-col gap-2">
      <div className="flex items-end gap-2.5">
        <div className="mr-auto">
          <SectionHeading>Schedules</SectionHeading>
          <p className="text-xs text-ink-muted">Each raises the flag's share step by step, for all devices or for one group.</p>
        </div>
        {creates && (
          <ChangeButton offer="Create schedule" of={flag.name} variant="secondary" onClick={onCreate}>
            Create
          </ChangeButton>
        )}
      </div>
      {read.isError ? (
        <p role="alert">{read.error.message}</p>
      ) : live.length === 0 ? (
        read.isSuccess && <p className="rounded-md border border-dashed border-line px-3 py-2.5 text-ink-muted">No schedule is running for this flag.</p>
      ) : (
        <ul className="flex flex-col gap-2">
          {live.map((schedule) => {
            const { words, kind } = STATES[schedule.state];
            return (
              <li
                key={schedule.group ?? ""}
                aria-label={schedule.group === null ? "All devices" : `Group ${schedule.group}`}
                className="flex flex-wrap items-center gap-x-4 gap-y-1.5 rounded-md border border-line bg-surface px-3 py-2.5"
              >
                <span className="min-w-28 font-medium">{schedule.group === null ? "All devices" : `Group ${schedule.group}`}</span>
                <Badge kind={kind}>{words}</Badge>
                <span className="flex flex-col gap-1">
                  <Steps schedule={schedule} />
                  <span className="text-xs text-ink-muted">
                    {rule(schedule)}
                    {schedule.schedule_template && ` · from the schedule template ${schedule.schedule_template}`}
                  </span>
                </span>
                <span className="mr-auto text-xs [overflow-wrap:anywhere]">{why(schedule)}</span>
                <Moves schedule={schedule} session={session} project={project} ask={ask} />
              </li>
            );
          })}
        </ul>
      )}
    </section>
  );
}
