/** One plugin: whether it runs and why it failed, what it says of itself, and what it is
 * granted, set to and held to, each changed where it is read. */
import { Link, useParams } from "@tanstack/react-router";
import { useState, type ReactNode } from "react";

import { Ago } from "../components/ago.tsx";
import { ChangeButton } from "../components/change-button.tsx";
import { Fact, Facts } from "../components/facts.tsx";
import { Breadcrumb, PageHeading, SectionHeading } from "../components/page-heading.tsx";
import { Badge } from "../components/ui/badge.tsx";
import { Table, TableCell, TableHead } from "../components/ui/table.tsx";
import { bytes } from "../lib/bytes.ts";
import { count } from "../lib/count.ts";
import { useSession } from "../lib/person.ts";
import { useProject } from "../lib/project.ts";
import { acts, bars, released, signedBy, state, supplies, type Grant, type Plugin } from "./describe.ts";
import { LimitPlugin, RemovePlugin, SetPlugin, TurnOff, TurnOn, UpdatePlugin } from "./dialogs.tsx";
import { GrantPlugin } from "./grant.tsx";
import { usePlugin } from "./reads.ts";

/** A part of the page, with what changes it. */
function Section({ title, onEdit, children }: { title: string; onEdit?: () => void; children: ReactNode }) {
  return (
    <section aria-label={title} className="flex flex-col gap-3">
      <div className="flex items-end gap-2.5">
        <div className="mr-auto">
          <SectionHeading>{title}</SectionHeading>
        </div>
        {onEdit && <ChangeButton offer={`Edit ${title.toLowerCase()}`} onClick={onEdit}>Edit</ChangeButton>}
      </div>
      {children}
    </section>
  );
}

const Card = ({ children }: { children: ReactNode }) => <div className="rounded-lg border border-line bg-surface">{children}</div>;
const Empty = ({ children }: { children: ReactNode }) => <p className="px-4 py-2.5">{children}</p>;
const None = () => <span className="text-ink-muted">None</span>;

const list = "[&_tr:last-child>td]:border-b-0";

function Status({ lines }: { lines: Plugin["status"] }) {
  return (
    <Card>
      {lines.length === 0 ? (
        <Empty>It has said nothing yet.</Empty>
      ) : (
        <dl>
          {lines.map(({ label, value }, index) => (
            <div key={index} className="grid gap-x-4 border-b border-line px-4 py-2.5 last:border-b-0 sm:grid-cols-[12rem_1fr]">
              <dt className="break-words text-ink-muted">{label}</dt>
              <dd className="min-w-0 break-words whitespace-pre-wrap">{value}</dd>
            </div>
          ))}
        </dl>
      )}
    </Card>
  );
}

function GrantFacts({ grant }: { grant: Grant }) {
  const as = acts(grant);
  return (
    <Facts>
      <Fact name="Projects">{grant.projects.join(", ") || <None />}</Fact>
      <Fact name="Role">
        {as?.role ?? <None />}
        {as?.limits && <span className="text-ink-muted">, {as.limits}</span>}
      </Fact>
      <Fact name="Storage">{grant.storage_bytes === null ? <None /> : bytes(grant.storage_bytes)}</Fact>
      <Fact name="Clock and timers">{grant.clock ? "Yes" : <None />}</Fact>
      <Fact name="Hosts it may call" className="col-span-2">
        {grant.hosts.length === 0 ? <None /> : <span className="font-mono text-xs">{grant.hosts.join(", ")}</span>}
      </Fact>
      <Fact name="Decisions" className="col-span-2">
        {bars(grant) ?? <None />}
      </Fact>
      <Fact name="Field source" className="col-span-2">
        {supplies(grant) ?? <None />}
      </Fact>
      <Fact name="Events it hears" className="col-span-full">
        {grant.events.length === 0 ? (
          <None />
        ) : (
          <span className="mt-0.5 flex flex-wrap gap-1.5">
            {grant.events.map((event) => (
              <Badge key={event} className="font-mono text-ink">
                {event}
              </Badge>
            ))}
          </span>
        )}
      </Fact>
    </Facts>
  );
}

function Settings({ plugin }: { plugin: Plugin }) {
  return (
    <Card>
      {plugin.settings_schema.length === 0 ? (
        <Empty>It takes no settings.</Empty>
      ) : (
        <Table aria-label="Settings" className={`min-w-[34rem] ${list}`}>
          <colgroup>
            <col width="20%" />
            <col width="35%" />
            <col />
          </colgroup>
          <thead>
            <tr>
              <TableHead scope="col">Setting</TableHead>
              <TableHead scope="col">Value</TableHead>
              <TableHead scope="col">What it does</TableHead>
            </tr>
          </thead>
          <tbody>
            {plugin.settings_schema.map(({ name, description }) => (
              <tr key={name}>
                <TableCell className="truncate font-semibold" title={name}>
                  {name}
                </TableCell>
                <TableCell className="break-words whitespace-pre-wrap">
                  {plugin.settings[name] ?? <span className="text-ink-muted">Not set</span>}
                </TableCell>
                <TableCell className="text-xs text-ink-muted">{description}</TableCell>
              </tr>
            ))}
          </tbody>
        </Table>
      )}
    </Card>
  );
}

function Limits({ plugin }: { plugin: Plugin }) {
  const { declared, used } = plugin;
  const ms = (time: number) => `${count(time)} ms`;
  // A call that ran at all took a millisecond.
  const ran = used.slowest_call_ms > 0 || used.peak_memory_bytes > 0;
  const row = (name: string, asked: string, held: string, most: string) => (
    <tr>
      <TableCell className="font-semibold">{name}</TableCell>
      <TableCell>{held}</TableCell>
      <TableCell>{asked}</TableCell>
      <TableCell>{ran ? most : <span className="text-ink-muted">No call yet</span>}</TableCell>
    </tr>
  );
  return (
    <Card>
      <Table aria-label="Limits" className={`min-w-[34rem] tabular-nums ${list}`}>
        <thead>
          <tr>
            <TableHead scope="col">Of one call</TableHead>
            <TableHead scope="col">Held to</TableHead>
            <TableHead scope="col">Asks for</TableHead>
            <TableHead scope="col">Most used</TableHead>
          </tr>
        </thead>
        <tbody>
          {row("Memory", bytes(declared.memory_bytes), bytes(plugin.memory_bytes), bytes(used.peak_memory_bytes, true))}
          {row("Time", ms(declared.call_timeout_ms), ms(plugin.call_timeout_ms), ms(used.slowest_call_ms))}
        </tbody>
      </Table>
    </Card>
  );
}

function Origin({ plugin }: { plugin: Plugin }) {
  const signed = signedBy(plugin.signed_by);
  return (
    <Facts>
      <Fact name="Version">{plugin.version ?? <span className="text-ink-muted">Unknown</span>}</Fact>
      <Fact name="Publisher">{signed.kind ? <Badge kind={signed.kind}>{signed.words}</Badge> : signed.words}</Fact>
      <Fact name="Installed">
        <Ago at={plugin.installed_at} className="text-[length:inherit] text-ink" />
      </Fact>
      <Fact name="Installed from">{plugin.source ? <span className="font-mono text-xs break-all">{plugin.source}</span> : "A file"}</Fact>
      {plugin.signed_by && (
        <Fact name="Fingerprint of the publisher's key" className="col-span-full lg:col-span-2">
          <span className="font-mono text-xs break-all">{plugin.signed_by.fingerprint}</span>
        </Fact>
      )}
      <Fact name="SHA-256" className="col-span-full lg:col-span-2">
        <span className="font-mono text-xs break-all">{plugin.sha256}</span>
      </Fact>
    </Facts>
  );
}

type Ask = "on" | "off" | "update" | "remove" | "grant" | "settings" | "limits";

export function PluginPage() {
  const project = useProject();
  const { name = "" } = useParams({ strict: false });
  const { data: session } = useSession(project);
  const admin = session?.install_admin ?? false;
  const { data: plugin, error } = usePlugin(name, admin);
  const [asked, ask] = useState<Ask>();

  const crumbs = <Breadcrumb to="/plugins" list="Plugins" name={name} project={project} />;
  if (!session || !plugin) {
    return (
      <>
        {crumbs}
        <PageHeading title={name} />
        {error ? <p role="alert">{error.message}</p> : <p>{session && !admin ? "Only install admins can see plugins." : "Loading…"}</p>}
      </>
    );
  }
  const { words, kind } = state(plugin);
  const context = { project, csrf: session.csrf, plugin, onClose: () => ask(undefined) };
  return (
    <>
      {crumbs}
      <header className="-mt-1 flex flex-col gap-1">
        <div className="flex flex-wrap items-center gap-2.5">
          <PageHeading title={plugin.name} />
          <Badge kind={kind}>{words}</Badge>
          <span className="mr-auto" />
          {plugin.state === "failed" && (
            <ChangeButton offer="Run again" variant="primary" onClick={() => ask("on")}>
              Run again
            </ChangeButton>
          )}
          {plugin.enabled ? (
            <ChangeButton offer="Turn off" onClick={() => ask("off")}>Turn off</ChangeButton>
          ) : (
            <ChangeButton offer="Turn on" variant="primary" onClick={() => ask("on")}>
              Turn on
            </ChangeButton>
          )}
          {released(plugin) && <ChangeButton offer="Update" onClick={() => ask("update")}>Update</ChangeButton>}
          <ChangeButton offer="Remove" variant="warning" onClick={() => ask("remove")}>
            Remove
          </ChangeButton>
        </div>
        {plugin.summary && <p className="text-ink-muted">{plugin.summary}</p>}
        {plugin.actions.length > 0 && (
          <p className="text-xs text-ink-muted">
            Operators run its actions from{" "}
            <Link to="/plugin-actions" search={{ project }}>
              Plugin actions
            </Link>{" "}
            in each project it is granted, and from a flag's page.
          </p>
        )}
      </header>
      {/* What was last read stays, and so does a change under way, when reading it again fails. */}
      {error && <p role="alert">{error.message}</p>}
      {plugin.failure && (
        <p className="rounded-lg border border-crit/35 bg-crit-soft px-4 py-2.5 text-crit">
          It was stopped <Ago at={plugin.failure.at} className="text-[length:inherit] text-crit" />: {plugin.failure.reason}
        </p>
      )}
      <Section title="Status">
        <Status lines={plugin.status} />
      </Section>
      <Section title="Grant" onEdit={() => ask("grant")}>
        <GrantFacts grant={plugin.grant as Grant} />
      </Section>
      <Section title="Settings" onEdit={plugin.settings_schema.length > 0 ? () => ask("settings") : undefined}>
        <Settings plugin={plugin} />
      </Section>
      <Section title="Limits" onEdit={() => ask("limits")}>
        <Limits plugin={plugin} />
      </Section>
      <Section title="Component">
        <Origin plugin={plugin} />
      </Section>
      {asked === "on" && <TurnOn {...context} />}
      {asked === "off" && <TurnOff {...context} />}
      {asked === "update" && <UpdatePlugin {...context} />}
      {asked === "remove" && <RemovePlugin {...context} />}
      {asked === "grant" && <GrantPlugin {...context} />}
      {asked === "settings" && <SetPlugin {...context} />}
      {asked === "limits" && <LimitPlugin {...context} />}
    </>
  );
}
