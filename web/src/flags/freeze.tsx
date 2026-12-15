/** Freezing a flag, so that no new device gets it, and unfreezing it (design/freezing.md). */
import { Snowflake } from "lucide-react";
import type { ReactNode } from "react";

import { operator } from "../api/client.ts";
import { ChangeDialog, type Context } from "../components/dialog.tsx";
import { Badge } from "../components/ui/badge.tsx";
import { count, devicesWord } from "../lib/count.ts";
import { targeting, type Flag } from "./describe.ts";
import { useReach } from "./dialogs.tsx";
import { Fact } from "./fact.tsx";

export const FrozenBadge = () => (
  <Badge className="inline-flex items-center gap-1 text-primary">
    <Snowflake aria-hidden="true" className="size-3" />
    Frozen
  </Badge>
);

type Props = Context & { flag: Flag; readsDevices: boolean };

/** Confirms a freeze or its end: what it does in words, then in numbers of devices. */
function Confirmation(
  props: Props & {
    change: "freeze" | "unfreeze";
    label: string;
    says: ReactNode;
    facts: (effect: { keeps: number; on: number; off: number }) => ReactNode;
    after?: ReactNode;
  },
) {
  const { flag, readsDevices, change, label, says, facts, after, project, csrf, onClose } = props;
  const preview = useReach(flag.name, { change }, props);
  const { keeps = 0, effect } = preview.data ?? {};
  const at = { params: { path: { name: flag.name } }, headers: { "X-IoF-CSRF": csrf } };
  const api = operator(project);
  return (
    <ChangeDialog<unknown>
      title={`${label} ${flag.name}`}
      project={project}
      onClose={onClose}
      className="w-[min(520px,94%)]"
      label={label}
      ready={preview.isSuccess}
      refused={preview.error?.message}
      change={() => (change === "freeze" ? api.PUT("/v1/flags/{name}/freeze", at) : api.DELETE("/v1/flags/{name}/freeze", at))}
    >
      <p className="mb-3">{says}</p>
      <div aria-live="polite">
        {effect ? (
          <ul className="border-b border-line">{facts({ keeps, on: effect.turns_on, off: effect.turns_off })}</ul>
        ) : (
          !preview.error && (
            <p className="text-ink-muted">{readsDevices ? "Counting devices…" : "You can't see devices, so there are no numbers to show."}</p>
          )
        )}
      </div>
      {after}
    </ChangeDialog>
  );
}

export function Freeze(props: Props) {
  return (
    <Confirmation
      {...props}
      change="freeze"
      label="Freeze"
      says="The devices that have it keep it. No other device gets it until it is unfrozen, whatever its settings say."
      facts={({ keeps, on, off }) => (
        <>
          <Fact number={keeps} words={`${devicesWord(keeps)} ${keeps === 1 ? "keeps" : "keep"} it`}>
            {keeps > 0 ? "The last flag set made for them has it on." : "The last flag set made for each device has it off."}
          </Fact>
          {on > 0 && (
            <Fact number={on} words="of them would be turned off by the settings" tone="warn">
              {on === 1 ? "It keeps" : "They keep"} it all the same, until it is unfrozen.
            </Fact>
          )}
          {off > 0 && (
            <Fact number={off} words={`${devicesWord(off)} ${off === 1 ? "doesn't" : "don't"} get it`} tone="warn">
              The rules turn it on there, but no flag set with it on was made for {off === 1 ? "it" : "them"} yet.
            </Fact>
          )}
        </>
      )}
    />
  );
}

export function Unfreeze(props: Props) {
  const { flag } = props;
  return (
    <Confirmation
      {...props}
      change="unfreeze"
      label="Unfreeze"
      says={
        <>
          Its settings decide what each device gets again: <b className="font-semibold">{targeting({ ...flag, frozen: null, disabled: null })}</b>.
        </>
      }
      facts={({ on, off }) => (
        <>
          {on === 0 && off === 0 && <li className="border-t border-line py-2.5 font-medium">No device changes at its next check-in.</li>}
          {off > 0 && (
            <Fact number={off} words={`${devicesWord(off)} turned off`} tone="warn">
              At {off === 1 ? "its" : "their"} next check-in.
            </Fact>
          )}
          {on > 0 && (
            <Fact number={on} words={`${devicesWord(on)} turned on`}>
              At {on === 1 ? "its" : "their"} next check-in.
            </Fact>
          )}
        </>
      )}
      after={flag.disabled && <p className="mt-3 text-warn">It is disabled, so it stays off until it is enabled.</p>}
    />
  );
}

/** How many devices a frozen flag stays on, where they may be counted. */
export const keptWords = (devices: number | undefined) =>
  devices === undefined ? "On for the devices that had it" : `On for ${count(devices)} ${devicesWord(devices)} that had it`;
