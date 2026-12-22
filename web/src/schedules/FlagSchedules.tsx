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
import { act, isLive, ladder, rule, STATES, why, type Schedule } from "./schedule.ts";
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
  const declared = useDeclaredAttachments(project, { enabled: session.schedules });
  const rollout = declared.data?.find((each) => each.plugin === PLUGIN && each.plugin_on);
  if (!session.schedules) return null;
  const given = rollout && flag.attachments?.find((each) => each.plugin === PLUGIN && each.name === rollout.name);
  const named = (given?.value as { schedule_template?: string } | undefined)?.schedule_template;
  const template = templates.data?.schedule_templates.find(({ name }) => name === named);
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
      {rollout && (
        <div
          aria-label="New schedules"
          role="group"
          className="flex flex-wrap items-center gap-x-4 gap-y-1.5 rounded-md border border-line bg-surface px-3 py-2.5"
        >
          <p className="mr-auto">
            {named === undefined ? (
              "A new schedule copies no schedule template: it is given its steps."
            ) : (
              <>
                A new schedule copies the schedule template <b>{named}</b>
                {template ? `: ${ladder(template.steps)}.` : templates.isSuccess ? ", which is no longer there." : "."}
              </>
            )}
          </p>
          {plans && (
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
          named={named}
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
  choices: string[];
  project: string | undefined;
  csrf: string;
  onClose: () => void;
}) {
  const { flag, attachment, named, choices, project, csrf, onClose } = props;
  const [chosen, setChosen] = useState(named ?? "");
  const path = { name: flag, plugin: PLUGIN, attachment };
  const headers = { "X-IoF-CSRF": csrf };
  return (
    <ChangeDialog
      title={`Schedule template of ${flag}`}
      project={project}
      onClose={onClose}
      label="Save"
      ready={chosen !== (named ?? "")}
      change={() =>
        chosen === ""
          ? operator(project).DELETE("/v1/flags/{name}/attachments/{plugin}/{attachment}", { params: { path }, headers })
          : operator(project).PUT("/v1/flags/{name}/attachments/{plugin}/{attachment}", { params: { path }, headers, body: { schedule_template: chosen } })
      }
    >
      <p className="mb-3 text-ink-muted">A new schedule of {flag} given no steps copies it. Schedules already created keep their own steps.</p>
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
