/** A flag's rollout schedules on its page (design/ui.md, "A flag's page"): the schedule template
 * a new schedule of the flag copies, which the plugin keeps as the flag's rollout, and each
 * running or paused schedule, one for all devices and one for each group, with its steps, why
 * it waits, and Pause, Resume and Stop, as the Rollout schedules page has them. */
import { useQuery } from "@tanstack/react-query";
import { useState } from "react";

import { answered, operator, type Session } from "../api/client.ts";
import { useDeclaredAttachments } from "../attachments/attachments.ts";
import { ChangeButton } from "../components/change-button.tsx";
import { ChangeDialog } from "../components/dialog.tsx";
import { field, Labelled } from "../components/form.tsx";
import { SectionHeading } from "../components/page-heading.tsx";
import { Badge } from "../components/ui/badge.tsx";
import type { Flag } from "../flags/describe.ts";
import { may } from "../lib/person.ts";
import { scheduleTemplatesQuery } from "./dialogs.tsx";
import { act, isLive, ladder, rule, STATES, why, type Schedule, type ScheduleTemplateFor } from "./schedule.ts";
import { type Ask, Moves, Steps } from "./SchedulesPage.tsx";

const PLUGIN = "rollout-schedules";

/** `creates` is whether the person may create a schedule of the flag now, and `plans` whether
 * they may change its rollout, as its other attachments. */
export function FlagSchedules(props: {
  flag: Flag;
  project: string | undefined;
  session: Session;
  creates: boolean;
  plans: boolean;
  onCreate: () => void;
  ask: Ask;
}) {
  const { flag, project, session, creates, plans, onCreate, ask } = props;
  const [changing, setChanging] = useState(false);
  const reads = may(session, "devices.read");
  // The same read as the reach bar's, so the two show the same schedules.
  const read = useQuery({
    queryKey: ["schedules", project],
    enabled: session.schedules && reads && flag.state === "active",
    queryFn: () => answered(act<{ schedules: Schedule[] }>(project, session.csrf, "list", {})),
  });
  const templates = useQuery({ ...scheduleTemplatesQuery(project, session.csrf, session.schedules && reads), refetchInterval: false });
  // The plugin declares the rollout, under a name of its own.
  const active = flag.state === "active";
  const declared = useDeclaredAttachments(project, { enabled: session.schedules && active });
  const rollout = declared.data?.find((each) => each.plugin === PLUGIN && each.plugin_on);
  // What a new schedule copies is the plugin's answer, as the Create form's is: only the plugin
  // reads its rollout.
  const copies = useQuery({
    queryKey: ["schedule-template-for", project, flag.name],
    enabled: Boolean(rollout) && session.schedules && active && reads,
    queryFn: () => answered(act<ScheduleTemplateFor>(project, session.csrf, "schedule-template-for", { flag: flag.name })),
  });
  // A closed flag takes no schedule, and its rollout keeps a section of its own.
  if (!session.schedules || !active) return null;
  const given = rollout && flag.attachments?.some((each) => each.plugin === PLUGIN && each.name === rollout.name);
  const template = copies.data?.schedule_template ?? undefined;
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
      {rollout && reads && (
        <div
          aria-label="New schedules"
          role="group"
          className="flex flex-wrap items-center gap-x-4 gap-y-1.5 rounded-md border border-line bg-surface px-3 py-2.5"
        >
          <p className="mr-auto">
            {template ? (
              <>
                A new schedule copies the schedule template <b>{template.name}</b>: {ladder(template.steps)}.
              </>
            ) : copies.isError ? (
              <span role="alert">{copies.error.message}</span>
            ) : !copies.isSuccess ? (
              "Reading which schedule template a new schedule copies"
            ) : given && copies.data.reason ? (
              `A new schedule copies no schedule template: ${copies.data.reason}.`
            ) : (
              "A new schedule copies no schedule template: it is given its steps."
            )}
          </p>
          {/* Once the plugin has answered, so that the dialog starts from what the rollout names; or
              failed to, so that the rollout can still be changed or removed. */}
          {plans && (copies.isSuccess || copies.isError) && (
            <ChangeButton offer="Change schedule template" of={flag.name} onClick={() => setChanging(true)}>
              Change
            </ChangeButton>
          )}
        </div>
      )}
      {live.length > 0 && (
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
      {changing && rollout && (
        <ChooseTemplate
          flag={flag.name}
          attachment={rollout.name}
          named={template?.name}
          given={Boolean(given)}
          choices={templates.data?.schedule_templates.map(({ name }) => name) ?? []}
          project={project}
          csrf={session.csrf}
          onClose={() => setChanging(false)}
        />
      )}
    </section>
  );
}

/** Sets the schedule template a new schedule of the flag copies, or none, which takes the
 * rollout off the flag. The plugin checks the name when it is saved. */
function ChooseTemplate(props: {
  flag: string;
  attachment: string;
  named: string | undefined;
  given: boolean;
  choices: string[];
  project: string | undefined;
  csrf: string;
  onClose: () => void;
}) {
  const { flag, attachment, named, given, choices, project, csrf, onClose } = props;
  const [chosen, setChosen] = useState(named ?? "");
  const path = { name: flag, plugin: PLUGIN, attachment };
  const headers = { "X-IoF-CSRF": csrf };
  return (
    <ChangeDialog
      title={`Schedule template of ${flag}`}
      project={project}
      onClose={onClose}
      label="Save"
      // A rollout naming a schedule template no longer there can be given another, or none.
      ready={chosen !== (named ?? "") || (given && named === undefined)}
      change={() =>
        chosen === ""
          ? operator(project).DELETE("/v1/flags/{name}/attachments/{plugin}/{attachment}", { params: { path }, headers })
          : operator(project).PUT("/v1/flags/{name}/attachments/{plugin}/{attachment}", { params: { path }, headers, body: { schedule_template: chosen } })
      }
    >
      <p className="mb-3 text-ink-muted">
        A new schedule of {flag} given no steps copies the schedule template chosen here. Schedules already created keep their own steps.
      </p>
      <Labelled label="Schedule template">
        <select className={field} value={chosen} onChange={(event) => setChosen(event.target.value)}>
          <option value="">None: each schedule is given its steps</option>
          {[...new Set([...choices, ...(named ? [named] : [])])].map((name) => (
            <option key={name} value={name}>
              {name}
            </option>
          ))}
        </select>
      </Labelled>
    </ChangeDialog>
  );
}
