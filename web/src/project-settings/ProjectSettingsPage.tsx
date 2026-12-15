/** What a project's admins set about the project as a whole, and what IoF knows of it that
 * they should see (design/ui.md, design/projects.md). A later setting of the project joins
 * here as a section of its own. */
import { Link } from "@tanstack/react-router";
import { useState } from "react";

import { Ago } from "../components/ago.tsx";
import { ChangeButton } from "../components/change-button.tsx";
import { Fact, Facts } from "../components/facts.tsx";
import { PageHeader, SectionHeading } from "../components/page-heading.tsx";
import { mayUnlimited, useSession } from "../lib/person.ts";
import { useProject } from "../lib/project.ts";
import { useProjectDetail, useTemplateRequirement, useTemplates } from "../lib/reads.ts";
import { SetRequirement } from "../templates/dialogs.tsx";

type Signer = { kind: "file" | "service"; key_id?: number } | null;

/** What signs the project's flag sets, which only the server's configuration sets. */
function signs(signer: Signer): string {
  if (signer === null) return "None: its devices get no flag sets until the server's configuration gives it a signer";
  if (signer.kind === "service") return "A signing service, which names its keys itself";
  return `Key ID ${signer.key_id}, from a key file`;
}

function About({ project }: { project: string | undefined }) {
  const { data, error } = useProjectDetail(project);
  if (!data) return error ? <p role="alert">{error.message}</p> : <p>Loading…</p>;
  return (
    <Facts label="Project">
      <Fact name="Name">
        <span className="font-mono">{data.name}</span>
      </Fact>
      {/* The default project is in every install from the start. */}
      <Fact name="Created">{data.created_at === 0 ? "With the install" : <Ago at={data.created_at} />}</Fact>
      <Fact name="Signing key" className="col-span-2">
        {signs(data.signer as Signer)}
      </Fact>
    </Facts>
  );
}

function Templates({ project, manages, onSet }: { project: string | undefined; manages: boolean; onSet: (required: boolean) => void }) {
  const { data, error } = useTemplateRequirement(project);
  if (!data) return error ? <p role="alert">{error.message}</p> : <p>Loading…</p>;
  const { required } = data;
  return (
    <section aria-label="Flag templates" className="flex flex-wrap items-center gap-2.5 rounded-lg border border-line bg-surface px-4 py-2.5">
      <p className="mr-auto">
        {required
          ? "Every new flag must be created from one of the project's templates, an import's too."
          : "New flags can be created with or without a template."}{" "}
        <Link to="/flag-templates" search={{ project }}>
          See the templates
        </Link>
      </p>
      {manages && (
        <ChangeButton offer={required ? "Stop requiring a template" : "Require a template"} onClick={() => onSet(!required)}>
          {required ? "Stop requiring" : "Require"}
        </ChangeButton>
      )}
    </section>
  );
}

export function ProjectSettingsPage() {
  const project = useProject();
  const { data: session } = useSession(project);
  const templates = useTemplates(project);
  const [asked, setAsked] = useState<boolean>();
  if (!session) return <PageHeader title="Project settings" />;
  const manages = mayUnlimited(session, "flag-templates.manage");
  return (
    <>
      <PageHeader title="Project settings" />
      <p className="text-ink-muted">The project's signer is set in the server's configuration, and can't be changed here.</p>
      <About project={project} />
      <SectionHeading>Flag templates</SectionHeading>
      <Templates project={project} manages={manages && templates.data !== undefined} onSet={setAsked} />
      {asked !== undefined && (
        <SetRequirement project={project} csrf={session.csrf} onClose={() => setAsked(undefined)} required={asked} templates={templates.data?.templates.length ?? 0} />
      )}
    </>
  );
}
