/** The devices that have checked in, and the removal of one by its ID. */
import { useState } from "react";

import { ChangeButton } from "../components/change-button.tsx";
import { PageHeader } from "../components/page-heading.tsx";
import { may, useSession } from "../lib/person.ts";
import { useProject } from "../lib/project.ts";
import { DeviceList } from "./DeviceList.tsx";
import { RemoveDevice, RequestReport, SetDeviceFields } from "./dialogs.tsx";

export function DevicesPage() {
  const project = useProject();
  const { data: session } = useSession(project);
  const [asked, setAsked] = useState<"remove" | "report" | "fields">();
  if (!session) return <PageHeader title="Devices" />;
  const reads = may(session, "devices.read");
  const context = { project, csrf: session.csrf, onClose: () => setAsked(undefined) };
  return (
    <>
      <PageHeader title="Devices">
        {/* With no list to open a device from, its changes are made here by its ID. */}
        {!reads && may(session, "groups.manage") && (
          <ChangeButton offer="Set the fields of a device" onClick={() => setAsked("fields")}>
            Set fields
          </ChangeButton>
        )}
        {!reads && may(session, "devices.request-report") && (
          <ChangeButton offer="Request a report from a device" onClick={() => setAsked("report")}>
            Request report
          </ChangeButton>
        )}
        {may(session, "devices.remove") && (
          <ChangeButton offer="Delete a device" variant="warning" onClick={() => setAsked("remove")}>
            Delete
          </ChangeButton>
        )}
      </PageHeader>
      {/* Another project's list starts anew: its versions are not this one's. */}
      {reads ? <DeviceList key={project} /> : <p>You can't see devices.</p>}
      {asked === "remove" && <RemoveDevice {...context} />}
      {asked === "report" && <RequestReport {...context} />}
      {asked === "fields" && <SetDeviceFields {...context} />}
    </>
  );
}
