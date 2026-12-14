/** The devices that have checked in, and the removal of one by its ID. */
import { useState } from "react";

import { PageHeader } from "../components/page-heading.tsx";
import { Button } from "../components/ui/button.tsx";
import { may, mayEverywhere, useSession } from "../lib/person.ts";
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
        {!reads && mayEverywhere(session, "groups.manage") && <Button onClick={() => setAsked("fields")}>Set fields</Button>}
        {!reads && may(session, "devices.request-report") && <Button onClick={() => setAsked("report")}>Request report</Button>}
        {may(session, "devices.remove") && (
          <Button variant="warning" onClick={() => setAsked("remove")}>
            Remove
          </Button>
        )}
      </PageHeader>
      {reads ? <DeviceList /> : <p>You can't see devices.</p>}
      {asked === "remove" && <RemoveDevice {...context} />}
      {asked === "report" && <RequestReport {...context} />}
      {asked === "fields" && <SetDeviceFields {...context} />}
    </>
  );
}
