/** How a project ships flags, on one page (design/ui.md, "Standards"; IOF-404): its standing
 * exclusions, which are added and removed here, its flag templates and whether one is
 * required, the decision hooks that approve a change, and the schedule templates its flags
 * roll out by. Each part says where it is changed, and an empty one what to do first. */
import { useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { useState, type ReactNode } from "react";

import { answered, operator, type Session } from "../api/client.ts";
import { Ago } from "../components/ago.tsx";
import { ChangeButton } from "../components/change-button.tsx";
import { PageHeader } from "../components/page-heading.tsx";
import { Badge } from "../components/ui/badge.tsx";
import { Button } from "../components/ui/button.tsx";
import { Table, TableCell, TableHead } from "../components/ui/table.tsx";
import { count } from "../lib/count.ts";
import { admin, may, useSession } from "../lib/person.ts";
import { useProject } from "../lib/project.ts";
import { useGroups, useTemplateRequirement, useTemplates } from "../lib/reads.ts";
import { scheduleTemplatesQuery } from "../schedules/dialogs.tsx";
import { duration, ladder, rule, type ScheduleTemplate, type Step } from "../schedules/schedule.ts";
import { gives, type Template } from "../templates/template.ts";
import {
  approvalLead,
  ASKED,
  askers,
  exclusionsEmpty,
  exclusionsLead,
  keepsOpen,
  labelled,
  NEVER_ASKED,
  rolloutOf,
  withoutRollout,
  summary,
  timeout,
  type Asker,
  type Chosen,
  type StandingExclusion,
} from "./describe.ts";
import { AddExclusion, RemoveExclusion } from "./dialogs.tsx";

type Project = string | undefined;
type Ask = { kind: "add" } | { kind: "remove"; exclusion: StandingExclusion };

const CARD = "rounded-lg border border-line bg-surface";
const WHERE = "text-xs text-ink-muted";

/** A part of the page: its number and heading, where it is changed, and what is done here. */
function Part(props: { id: string; number: number; title: string; where: ReactNode; actions?: ReactNode; lead: string; children: ReactNode }) {
  const { id, number, title, where, actions, lead, children } = props;
  return (
    <section id={id} aria-labelledby={`${id}-heading`} className="mt-3 flex scroll-mt-4 flex-col gap-2.5">
      <div className="flex flex-wrap items-center gap-2.5">
        <h2 className="mr-auto text-[15px] font-semibold">
          <span aria-hidden="true" className="mr-2 text-xs font-normal text-ink-muted tabular-nums">
            {number}
          </span>
          <span id={`${id}-heading`}>{title}</span>
        </h2>
        <span className={WHERE}>{where}</span>
        {actions}
      </div>
      <p className="-mt-1 max-w-[80ch] text-ink-muted">{lead}</p>
      {children}
    </section>
  );
}

/** What a part says when it has nothing, with the way to start where the person may. */
function Empty({ children, start }: { children: ReactNode; start?: ReactNode }) {
  return (
    <div className={`${CARD} flex flex-wrap items-center gap-3 px-4 py-3`}>
      <p className="mr-auto max-w-[72ch]">{children}</p>
      {start}
    </div>
  );
}

function Loading({ error }: { error: Error | null }) {
  return error ? <p role="alert">{error.message}</p> : <p>Loading…</p>;
}

/** A schedule template's steps as a ladder, each with its wait, or only the shares. */
function Ladder({ steps, small = false }: { steps: Step[]; small?: boolean }) {
  return (
    <span role="img" aria-label={ladder(steps)} className="inline-flex flex-wrap items-center gap-1">
      {steps.map(({ percent, wait_seconds: wait }, at) => {
        const last = at === steps.length - 1;
        return (
          <span key={at} className="inline-flex items-center gap-1">
            {at > 0 && <span className="text-xs text-ink-muted">→</span>}
            <span className={`inline-flex min-w-12 flex-col items-center rounded-md border px-2 py-0.5 ${last ? "border-good text-good" : "border-line"}`}>
              <b className="text-[13px] tabular-nums">{percent}%</b>
              {!small && <span className="text-[11px] text-ink-muted">{last && wait === 0 ? "then stays" : `for ${duration(wait)}`}</span>}
            </span>
          </span>
        );
      })}
    </span>
  );
}

function Summary({ strip }: { strip: [string, string][] }) {
  return (
    <dl aria-label="In short" className={`${CARD} grid grid-cols-2 gap-4 px-4 py-3 md:grid-cols-4`}>
      {strip.map(([term, said]) => (
        <div key={term}>
          <dt className="text-xs text-ink-muted">{term}</dt>
          <dd className="font-semibold">{said}</dd>
        </div>
      ))}
    </dl>
  );
}

function Exclusions(props: {
  project: Project;
  exclusions: StandingExclusion[];
  counted: boolean;
  manages: boolean;
  readsDevices: boolean;
  groups: number | undefined;
  onRemove: (exclusion: StandingExclusion) => void;
}) {
  const { project, exclusions, counted, manages, readsDevices, groups, onRemove } = props;
  if (exclusions.length === 0) {
    const { before, after } = exclusionsEmpty(groups);
    return (
      <Empty>
        {after === undefined ? (
          before
        ) : (
          <>
            {before}{" "}
            <Link to="/groups" search={{ project }}>
              Groups
            </Link>{" "}
            {after}
          </>
        )}
      </Empty>
    );
  }
  return (
    <div className={CARD}>
      <Table aria-label="Standing exclusions" className="min-w-[44rem] [&_tr:last-child>td]:border-b-0">
        <colgroup>
          <col width="26%" />
          {counted && <col width="12%" />}
          <col />
          {counted && <col width="18%" />}
          {manages && <col width="104px" />}
        </colgroup>
        <thead>
          <tr>
            <TableHead scope="col">Group</TableHead>
            {counted && <TableHead scope="col">Devices</TableHead>}
            <TableHead scope="col">Why</TableHead>
            {counted && <TableHead scope="col">Keeps from closing as kept</TableHead>}
            {manages && (
              <TableHead scope="col">
                <span className="sr-only">Changes</span>
              </TableHead>
            )}
          </tr>
        </thead>
        <tbody>
          {exclusions.map((exclusion) => (
            <tr key={exclusion.group} className="hover:bg-surface-hover">
              <TableCell>
                <span className="block truncate font-semibold" title={exclusion.group}>
                  {readsDevices ? (
                    <Link to="/groups/$name" params={{ name: exclusion.group }} search={{ project }}>
                      {exclusion.group}
                    </Link>
                  ) : (
                    exclusion.group
                  )}
                </span>
                <span className="block truncate text-xs text-ink-muted">
                  Added by {exclusion.added_by}, <Ago at={exclusion.added_at} />
                </span>
              </TableCell>
              {counted && <TableCell className="tabular-nums">{count(exclusion.devices ?? 0)}</TableCell>}
              <TableCell className="text-xs break-words">{exclusion.why}</TableCell>
              {counted && <TableCell className="tabular-nums">{keepsOpen(exclusion.keeps_open ?? 0)}</TableCell>}
              {manages && (
                <TableCell className="py-1.5 text-right">
                  <ChangeButton
                    offer="Remove standing exclusion"
                    of={exclusion.group}
                    variant="warning"
                    aria-label={`Remove ${exclusion.group}`}
                    onClick={() => onRemove(exclusion)}
                  >
                    Remove
                  </ChangeButton>
                </TableCell>
              )}
            </tr>
          ))}
        </tbody>
      </Table>
    </div>
  );
}

function Requirement({ project, required }: { project: Project; required: boolean }) {
  return (
    <div className={`${CARD} flex flex-wrap items-center gap-2.5 px-4 py-2.5`}>
      <p className="mr-auto">
        {required ? (
          <>
            <Badge kind="good">Required</Badge> Every new flag, an import's too, is created from one of these templates.
          </>
        ) : (
          <>
            <Badge>Not required</Badge> New flags can be created with or without a template.
          </>
        )}
      </p>
      <span className={WHERE}>
        Set in{" "}
        <Link to="/project-settings" search={{ project }}>
          Project settings
        </Link>
      </span>
    </div>
  );
}

function Rollout({ project, chosen }: { project: Project; chosen: Chosen | undefined }) {
  if (!chosen) return <span className="text-ink-muted">None: a schedule created for its flags is given its steps</span>;
  if (chosen.missing !== undefined) {
    return (
      <div className="flex flex-col gap-1 border-l-2 border-warn pl-2.5">
        <span>Schedule template {chosen.missing}</span>
        <span className="text-xs text-warn">
          Missing: no schedule template has this name now, so a schedule created for its flags is refused until the rollout names one
        </span>
      </div>
    );
  }
  const { scheduleTemplate } = chosen;
  return (
    <div className="flex flex-col gap-1 border-l-2 border-primary pl-2.5">
      <span>
        Schedule template{" "}
        <Link to="/schedules/templates" search={{ project }}>
          {scheduleTemplate.name}
        </Link>
      </span>
      <Ladder steps={scheduleTemplate.steps} small />
      <span className="text-xs text-ink-muted">Attached by the plugin rollout-schedules</span>
    </div>
  );
}

function Templates({ project, templates, rollouts }: { project: Project; templates: Template[]; rollouts: Map<string, Chosen> | undefined }) {
  return (
    <div className={CARD}>
      <Table aria-label="Flag templates" className="min-w-[44rem] [&_tr:last-child>td]:border-b-0">
        <colgroup>
          <col width="24%" />
          <col />
          {rollouts && <col width="34%" />}
        </colgroup>
        <thead>
          <tr>
            <TableHead scope="col">Template</TableHead>
            <TableHead scope="col">Gives a new flag</TableHead>
            {rollouts && <TableHead scope="col">Rollout</TableHead>}
          </tr>
        </thead>
        <tbody>
          {templates.map((template) => {
            const said = gives(rollouts ? withoutRollout(template) : template);
            return (
              <tr key={template.name} className="align-top hover:bg-surface-hover">
                <TableCell className="align-top">
                  <Link to="/flag-templates" search={{ project }} className="block truncate font-mono font-semibold" title={template.name}>
                    {template.name}
                  </Link>
                  <span className="block text-xs text-ink-muted">
                    Made <Ago at={template.created_at} />
                  </span>
                </TableCell>
                <TableCell className="align-top">
                  {said.length === 0 ? (
                    <span className="text-ink-muted">Nothing: a flag made from it starts empty</span>
                  ) : (
                    <ul className="flex flex-col gap-0.5">
                      {said.map((line) => {
                        const [label, value] = labelled(line);
                        return (
                          <li key={line} className="break-words">
                            {label && <b>{label}:</b>} {value}
                          </li>
                        );
                      })}
                    </ul>
                  )}
                </TableCell>
                {rollouts && (
                  <TableCell className="align-top">
                    <Rollout project={project} chosen={rollouts.get(template.name)} />
                  </TableCell>
                )}
              </tr>
            );
          })}
        </tbody>
      </Table>
    </div>
  );
}

function Askers({ asking, project }: { asking: Asker[]; project: string | undefined }) {
  return (
    <>
      <div className={CARD}>
        <Table aria-label="Decision hooks" className="min-w-[40rem] [&_tr:last-child>td]:border-b-0">
          <colgroup>
            <col />
            <col width="14%" />
            <col width="22%" />
          </colgroup>
          <thead>
            <tr>
              <TableHead scope="col">Asked</TableHead>
              <TableHead scope="col">Timeout</TableHead>
              <TableHead scope="col">With no answer</TableHead>
            </tr>
          </thead>
          <tbody>
            {asking.map((asker) => (
              <tr key={asker.name} className="hover:bg-surface-hover">
                <TableCell>
                  {asker.id === undefined ? (
                    <span className="block truncate font-semibold" title={asker.name}>
                      {asker.name}
                    </span>
                  ) : (
                    <Link
                      to="/decision-hooks/$id"
                      params={{ id: String(asker.id) }}
                      search={{ project }}
                      title={asker.name}
                      className="block truncate font-semibold text-primary no-underline hover:underline"
                    >
                      {asker.name}
                    </Link>
                  )}
                  <span className="block text-xs text-ink-muted">
                    {asker.id === undefined ? "Granted to the project as a decision hook" : `ID ${asker.id}`}
                  </span>
                </TableCell>
                <TableCell className="tabular-nums">{timeout(asker.timeout_ms)}</TableCell>
                <TableCell>{asker.on_no_answer === "deny" ? <Badge kind="crit">Refuse the change</Badge> : <Badge>Allow the change</Badge>}</TableCell>
              </tr>
            ))}
          </tbody>
        </Table>
      </div>
      <p className="text-ink-muted">All are asked at once, and one refusal refuses the change.</p>
    </>
  );
}

function AskedAbout() {
  const list = (heading: string, items: string[], dot: string) => (
    <div className="px-4 py-3">
      <h3 className="mb-1.5 flex items-center gap-2 font-semibold">
        <span aria-hidden="true" className={`size-2 rounded-full ${dot}`} />
        {heading}
      </h3>
      <ul aria-label={heading} className="list-disc space-y-1 pl-5">
        {items.map((item) => (
          <li key={item}>{item}</li>
        ))}
      </ul>
    </div>
  );
  return (
    <div className={`${CARD} grid divide-line md:grid-cols-2 md:divide-x`}>
      {list("Asked first", ASKED, "bg-warn")}
      {list("Never asked: these only move devices toward off, or grant access", NEVER_ASKED, "bg-good")}
    </div>
  );
}

function ScheduleTemplates({ project, scheduleTemplates }: { project: Project; scheduleTemplates: ScheduleTemplate[] }) {
  return (
    <div className={CARD}>
      <Table aria-label="Schedule templates" className="min-w-[46rem] [&_tr:last-child>td]:border-b-0">
        <colgroup>
          <col width="18%" />
          <col />
          <col width="24%" />
          <col width="20%" />
        </colgroup>
        <thead>
          <tr>
            <TableHead scope="col">Schedule template</TableHead>
            <TableHead scope="col">Steps</TableHead>
            <TableHead scope="col">Each step</TableHead>
            <TableHead scope="col">Chosen in</TableHead>
          </tr>
        </thead>
        <tbody>
          {scheduleTemplates.map((scheduleTemplate) => (
            <tr key={scheduleTemplate.name} className="hover:bg-surface-hover">
              <TableCell>
                <Link to="/schedules/templates" search={{ project }} className="block truncate font-semibold" title={scheduleTemplate.name}>
                  {scheduleTemplate.name}
                </Link>
              </TableCell>
              <TableCell>
                <Ladder steps={scheduleTemplate.steps} />
              </TableCell>
              <TableCell className="text-xs">{rule(scheduleTemplate)}</TableCell>
              <TableCell className="text-xs break-words">
                {(scheduleTemplate.chosen_in ?? []).length > 0 ? (
                  <span className="font-mono">{scheduleTemplate.chosen_in!.join(", ")}</span>
                ) : (
                  <span className="text-ink-muted">No flag template</span>
                )}
              </TableCell>
            </tr>
          ))}
        </tbody>
      </Table>
    </div>
  );
}

/** A way to start, shown as a button that leads to the page where it is done. */
function Start({ to, project, children }: { to: string; project: Project; children: string }) {
  return (
    <Button asChild>
      <Link to={to} search={{ project }}>
        {children}
      </Link>
    </Button>
  );
}

function Page({ session, project }: { session: Session; project: Project }) {
  const readsDevices = may(session, "devices.read");
  // A standing exclusion decides every flag's reach, so it is a project admin's.
  const managesStanding = may(session, "standing-exclusions.manage");
  const readsHooks = admin(session);
  const schedulesOn = session.schedules;
  const readsScheduleTemplates = schedulesOn && readsDevices;

  const standing = useQuery({ queryKey: ["standing-exclusions", project], queryFn: () => answered(operator(project).GET("/v1/standing-exclusions")) });
  const groups = useGroups(project, { enabled: managesStanding && readsDevices });
  const templates = useTemplates(project);
  const requirement = useTemplateRequirement(project);
  const hooks = useQuery({ queryKey: ["decision-hooks", project], enabled: readsHooks, queryFn: () => answered(operator(project).GET("/v1/decision-hooks")) });
  const scheduleTemplates = useQuery({ ...scheduleTemplatesQuery(project, session.csrf, readsScheduleTemplates) });
  const [asked, setAsked] = useState<Ask>();

  const exclusions = standing.data?.standing_exclusions;
  const counted = standing.data?.devices !== undefined;
  const groupCount = groups.data?.groups.length;
  const asking = hooks.data ? askers(hooks.data.hooks, hooks.data.plugins) : undefined;
  const listed = scheduleTemplates.data?.schedule_templates;
  const rollouts = readsScheduleTemplates && listed ? rolloutOf(listed, scheduleTemplates.data?.missing) : undefined;
  const strip = summary({
    exclusions: exclusions && { groups: exclusions.map(({ group }) => group), held: standing.data?.devices },
    required: requirement.data?.required,
    templates: templates.data?.templates.length,
    asking: asking?.length,
    scheduleTemplates: readsScheduleTemplates ? listed?.length : undefined,
  });
  const context = { project, csrf: session.csrf, onClose: () => setAsked(undefined) };
  const groupsLink = (
    <Link to="/groups" search={{ project }}>
      Groups
    </Link>
  );

  return (
    <>
      <PageHeader title="Standards" />
      <p className="max-w-[80ch] text-ink-muted">
        How the project ships flags, from top to bottom: which devices no flag reaches, what a new flag starts with, who approves turning it on, and how it
        rolls out. Each part says where it is changed.{strip === undefined && " This project has none of them yet; each part says what to do first."}
      </p>
      {strip && <Summary strip={strip} />}

      <Part
        id="exclusions"
        number={1}
        title="Standing exclusions"
        where={<>Changed here, by the project's admins · members in {groupsLink}</>}
        actions={
          managesStanding &&
          exclusions !== undefined && (
            <ChangeButton offer="Add standing exclusion" disabled={groupCount === 0} onClick={() => setAsked({ kind: "add" })}>
              Add exclusion
            </ChangeButton>
          )
        }
        lead={exclusionsLead(exclusions?.length ?? 0, standing.data?.devices)}
      >
        {exclusions ? (
          <Exclusions
            project={project}
            exclusions={exclusions}
            counted={counted}
            manages={managesStanding}
            readsDevices={readsDevices}
            groups={groupCount}
            onRemove={(exclusion) => setAsked({ kind: "remove", exclusion })}
          />
        ) : (
          <Loading error={standing.error} />
        )}
      </Part>

      <Part
        id="templates"
        number={2}
        title="Flag templates"
        where={
          <>
            Changed in{" "}
            <Link to="/flag-templates" search={{ project }}>
              Flag templates
            </Link>
          </>
        }
        lead="What a new flag starts with, its rollout included. A template is trusted as far as what it sets: creating a flag from one needs only the permission to create a flag."
      >
        {requirement.data ? <Requirement project={project} required={requirement.data.required} /> : <Loading error={requirement.error} />}
        {!templates.data ? (
          <Loading error={templates.error} />
        ) : templates.data.templates.length === 0 ? (
          <Empty
            start={
              may(session, "flag-templates.manage") && (
                <Start to="/flag-templates" project={project}>
                  Create flag template
                </Start>
              )
            }
          >
            No flag templates. A template gives each new flag made from it the same limits, owners, fields, settings and rollout. Create one in{" "}
            <Link to="/flag-templates" search={{ project }}>
              Flag templates
            </Link>
            , then require it in{" "}
            <Link to="/project-settings" search={{ project }}>
              Project settings
            </Link>{" "}
            if every flag should start from one.
          </Empty>
        ) : (
          <Templates project={project} templates={templates.data.templates} rollouts={rollouts} />
        )}
      </Part>

      <Part
        id="approval"
        number={3}
        title="Approval"
        where={
          readsHooks ? (
            <>
              Changed in{" "}
              <Link to="/decision-hooks" search={{ project }}>
                Decision hooks
              </Link>
              , by the project's admins
            </>
          ) : (
            "Changed by the project's admins"
          )
        }
        lead={approvalLead(readsHooks ? asking : undefined)}
      >
        {!readsHooks ? (
          <Empty>Only the project's admins see which services approve changes.</Empty>
        ) : !asking ? (
          <Loading error={hooks.error} />
        ) : asking.length === 0 ? (
          <Empty
            start={
              <Start to="/decision-hooks" project={project}>
                Register decision hook
              </Start>
            }
          >
            No decision hooks. A change takes effect as soon as someone who may make it does. Register one in{" "}
            <Link to="/decision-hooks" search={{ project }}>
              Decision hooks
            </Link>{" "}
            to have a service approve each change below before it can turn a flag on.
          </Empty>
        ) : (
          <Askers project={project} asking={asking} />
        )}
        <AskedAbout />
      </Part>

      {schedulesOn && (
        <Part
          id="schedule-templates"
          number={4}
          title="Schedule templates"
          where={
            <>
              Changed in{" "}
              <Link to="/schedules" search={{ project }}>
                Rollout schedules
              </Link>{" "}
              › Schedule templates
            </>
          }
          lead="The steps, share and revert limit a rollout schedule is created from. A flag template chooses one; a schedule created for its flags with no steps of its own uses it."
        >
          {!readsDevices ? (
            <Empty>You can't see schedule templates.</Empty>
          ) : !listed ? (
            <Loading error={scheduleTemplates.error} />
          ) : listed.length === 0 ? (
            <Empty
              start={
                admin(session) && (
                  <Start to="/schedules/templates" project={project}>
                    Create schedule template
                  </Start>
                )
              }
            >
              No schedule templates. Create one, then choose it in a flag template, so each flag made from that template rolls out the same way.
            </Empty>
          ) : (
            <ScheduleTemplates project={project} scheduleTemplates={listed} />
          )}
        </Part>
      )}

      {asked?.kind === "add" && <AddExclusion {...context} taken={exclusions?.map(({ group }) => group) ?? []} readsDevices={readsDevices} />}
      {asked?.kind === "remove" && <RemoveExclusion {...context} exclusion={asked.exclusion} readsDevices={readsDevices} />}
    </>
  );
}

export function StandardsPage() {
  const project = useProject();
  const { data: session } = useSession(project);
  if (!session) return <PageHeader title="Standards" />;
  return <Page session={session} project={project} />;
}
