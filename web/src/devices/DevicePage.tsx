/** One device: what it last reported, its fields, and how each flag resolves for it. */
import { useQuery } from "@tanstack/react-query";
import { Link, useParams } from "@tanstack/react-router";
import { useState, type ReactNode } from "react";

import { answered, operator } from "../api/client.ts";
import { Ago } from "../components/ago.tsx";
import { Breadcrumb, PageHeading, SectionHeading } from "../components/page-heading.tsx";
import { Badge } from "../components/ui/badge.tsx";
import { Button } from "../components/ui/button.tsx";
import { Table, TableCell, TableHead } from "../components/ui/table.tsx";
import { count } from "../lib/count.ts";
import { may, mayEverywhere, useSession } from "../lib/person.ts";
import { REFRESH_MS } from "../lib/polling.ts";
import { useProject } from "../lib/project.ts";
import { decided, health, pending, refusalWords, reported, type Device, type DeviceFlag } from "./describe.ts";
import { RemoveDevice, RequestReport, SetDeviceFields } from "./dialogs.tsx";

const Fact = ({ name, children }: { name: string; children: ReactNode }) => (
  <div className="min-w-0">
    <dt className="text-xs text-ink-muted">{name}</dt>
    <dd className="break-words">{children}</dd>
  </div>
);

function Facts({ device }: { device: Device }) {
  return (
    <section aria-label="Device" className="rounded-lg border border-line bg-surface px-4 py-3.5">
      <dl className="grid grid-cols-2 gap-x-6 gap-y-3 sm:grid-cols-3 lg:grid-cols-4">
        <Fact name="Firmware">{device.firmware_version ?? "—"}</Fact>
        <Fact name="Hardware">{device.hardware_revision ?? "—"}</Fact>
        <Fact name="Last check-in">
          <Ago at={device.last_check_in} className="text-[length:inherit] text-ink" />
        </Fact>
        <Fact name="First check-in">
          <Ago at={device.first_check_in} className="text-[length:inherit] text-ink" />
        </Fact>
        <Fact name="Flag set held">{device.held_set ?? "None"}</Fact>
        <Fact name="Signing keys held">{device.key_ids?.join(", ") || "—"}</Fact>
        <Fact name="Protocol version">{device.protocol_version?.join(".") ?? "—"}</Fact>
        <Fact name="Full report">{device.full_report_requested ? "Requested, sent at its next check-in" : "Not requested"}</Fact>
      </dl>
    </section>
  );
}

const rows = "[&_tr:last-child>td]:border-b-0";

function Fields({ device }: { device: Device }) {
  const fields = Object.entries(device.fields ?? {});
  return (
    <div className="rounded-lg border border-line bg-surface">
      {fields.length === 0 ? (
        <p className="px-4 py-2.5">No fields are set.</p>
      ) : (
        <Table aria-label="Fields" className={`min-w-[30rem] ${rows}`}>
          <thead>
            <tr>
              <TableHead scope="col">Field</TableHead>
              <TableHead scope="col">Value</TableHead>
              <TableHead scope="col">Set by</TableHead>
            </tr>
          </thead>
          <tbody>
            {fields.map(([name, value]) => {
              const source = device.field_sources?.[name];
              return (
                <tr key={name}>
                  <TableCell className="truncate font-semibold" title={name}>
                    {name}
                  </TableCell>
                  <TableCell className="break-words">{value}</TableCell>
                  <TableCell>
                    {source?.source === "device" ? "The device" : "An operator"} {source?.at !== undefined && <Ago at={source.at} />}
                  </TableCell>
                </tr>
              );
            })}
          </tbody>
        </Table>
      )}
    </div>
  );
}

function FlagRow({ flag, project }: { flag: DeviceFlag; project: string | undefined }) {
  const { on, why } = decided(flag);
  const last = reported(flag);
  const left = pending(flag);
  return (
    <tr className="hover:bg-surface-hover">
      <TableCell>
        <Link
          to="/flags/$name"
          params={{ name: flag.name }}
          search={{ project }}
          title={flag.name}
          className="block truncate font-semibold text-primary no-underline hover:underline"
        >
          {flag.name}
        </Link>
      </TableCell>
      <TableCell>
        <span className="flex items-baseline gap-2">
          <Badge kind={on ? "good" : "neutral"}>{on ? "On" : "Off"}</Badge>
          <span className="min-w-0 text-xs text-ink-muted">{why}</span>
        </span>
      </TableCell>
      <TableCell>
        {last ? (
          <span className="flex items-baseline gap-2">
            <Badge kind={last.kind}>{last.words}</Badge>
            {last.detail && <span className="min-w-0 text-xs text-ink-muted">{last.detail}</span>}
          </span>
        ) : (
          <span className="text-ink-muted">—</span>
        )}
      </TableCell>
      <TableCell className="text-xs text-ink-muted">{left ?? "—"}</TableCell>
    </tr>
  );
}

/** The flags the device's firmware has, and those it does not on request. */
function Flags({ device, project }: { device: Device; project: string | undefined }) {
  const supported = device.flags.filter((flag) => flag.resolution !== "unsupported");
  const others = device.flags.filter((flag) => flag.resolution === "unsupported");
  return (
    <div className="rounded-lg border border-line bg-surface">
      {supported.length === 0 ? (
        <p className="px-4 py-2.5">Its firmware has none of the project's flags.</p>
      ) : (
        <Table aria-label="Flags" className={`min-w-[46rem] ${rows}`}>
          <colgroup>
            <col />
            <col width="32%" />
            <col width="22%" />
            <col width="20%" />
          </colgroup>
          <thead>
            <tr>
              <TableHead scope="col">Flag</TableHead>
              <TableHead scope="col">Should be</TableHead>
              <TableHead scope="col">Last reported</TableHead>
              <TableHead scope="col">Waiting</TableHead>
            </tr>
          </thead>
          <tbody>
            {supported.map((flag) => (
              <FlagRow key={flag.name} flag={flag} project={project} />
            ))}
          </tbody>
        </Table>
      )}
      {device.unknown_flags.length > 0 && (
        <p className="border-t border-line px-4 py-2.5 text-warn">
          Its firmware also has {device.unknown_flags.length === 1 ? "a flag" : "flags"} IoF does not know:{" "}
          <span className="font-mono text-xs">{device.unknown_flags.join(", ")}</span>
        </p>
      )}
      {others.length > 0 && (
        <details className="border-t border-line px-4 py-2.5">
          <summary className="cursor-pointer text-xs text-ink-muted">
            {count(others.length)} {others.length === 1 ? "flag" : "flags"} its firmware does not have
          </summary>
          <ul className="mt-1.5 flex flex-wrap gap-x-4 gap-y-1">
            {others.map((flag) => (
              <li key={flag.name}>
                <Link to="/flags/$name" params={{ name: flag.name }} search={{ project }} className="no-underline hover:underline">
                  {flag.name}
                </Link>
              </li>
            ))}
          </ul>
        </details>
      )}
    </div>
  );
}

export function DevicePage() {
  const project = useProject();
  const { id = "" } = useParams({ strict: false });
  const { data: session } = useSession(project);
  const reads = may(session, "devices.read");
  const [asked, setAsked] = useState<"remove" | "report" | "fields">();
  const { data: device, error } = useQuery({
    queryKey: ["device", project, id],
    enabled: reads,
    refetchInterval: REFRESH_MS,
    queryFn: () => answered(operator(project).GET("/v1/devices/{id}", { params: { path: { id } } })),
  });

  const crumbs = <Breadcrumb to="/devices" list="Devices" name={id} project={project} />;
  if (!session || !device) {
    return (
      <>
        {crumbs}
        <PageHeading title={id} />
        {error ? <p role="alert">{error.message}</p> : <p>{session && !reads ? "You can't see devices." : "Loading…"}</p>}
      </>
    );
  }
  const { words, kind } = health(device);
  const context = { project, csrf: session.csrf, device, onClose: () => setAsked(undefined) };
  return (
    <>
      {crumbs}
      <header className="-mt-1 flex flex-wrap items-center gap-2.5">
        <PageHeading title={device.id} />
        <Badge kind={kind}>{words}</Badge>
        <span className="mr-auto" />
        {may(session, "devices.request-report") && !device.full_report_requested && (
          <Button onClick={() => setAsked("report")}>Request report</Button>
        )}
        {may(session, "devices.remove") && (
          <Button variant="warning" onClick={() => setAsked("remove")}>
            Remove
          </Button>
        )}
      </header>

      {/* What was last read stays, and so does a change under way, when reading it again fails. */}
      {error && <p role="alert">{error.message}</p>}
      {device.refusal && (
        <p className="rounded-lg border border-crit/35 bg-crit-soft px-4 py-2.5 text-crit">
          It refused {device.refusal.set === 0 ? "its latest flag set" : `flag set ${device.refusal.set}`}:{" "}
          {refusalWords(device.refusal)}. It keeps running the flags it has.
        </p>
      )}
      <Facts device={device} />

      <SectionHeading>Flags</SectionHeading>
      <Flags device={device} project={project} />

      <div className="flex items-end gap-2.5">
        <div className="mr-auto">
          <SectionHeading>Fields</SectionHeading>
        </div>
        {mayEverywhere(session, "groups.manage") && <Button onClick={() => setAsked("fields")}>Edit</Button>}
      </div>
      <Fields device={device} />

      {asked === "remove" && <RemoveDevice {...context} />}
      {asked === "report" && <RequestReport {...context} />}
      {asked === "fields" && <SetDeviceFields {...context} />}
    </>
  );
}
