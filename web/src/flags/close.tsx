/** Closing a flag, reopening it, and what a closed flag's page says (design/lifecycle.md).
 * Closing is never refused for what devices have not proven, so the dialog says it first. */
import { useQuery } from "@tanstack/react-query";
import { useState, type ReactNode } from "react";

import { operator } from "../api/client.ts";
import { Dialog, Failure, PREVIEW, useMake, type Context } from "../components/dialog.tsx";
import { Button } from "../components/ui/button.tsx";
import { ago } from "../lib/ago.ts";
import { cn } from "../lib/cn.ts";
import { count, devicesWord } from "../lib/count.ts";
import { utc } from "../lib/time.ts";
import { readStatus, type DeviceCounts } from "./cells.tsx";
import { readDeclared, useDeclared, Versions } from "./declared.tsx";
import { targeting, type Flag } from "./describe.ts";
import { ONCE, readReach } from "./dialogs.tsx";
import { canReopen, CLOSED, closeBody, olderGets, REOPEN_BODY, type Outcome } from "./lifecycle.ts";

const OUTCOMES = {
  kept: {
    title: "Keep the behaviour",
    says: "It stays in the firmware. Older firmware keeps getting it on.",
    button: "Close as kept",
    then: "remove the flag's check from the firmware and keep the behaviour.",
  },
  dropped: {
    title: "Drop the behaviour",
    says: "It comes out of the firmware. Older firmware gets it off.",
    button: "Close as dropped",
    then: "remove the flag's check and the behaviour from the firmware.",
  },
} as const;

/** Puts the flag in a state, then reads every page again. */
function move(flag: string, body: ReturnType<typeof closeBody> | typeof REOPEN_BODY, { project, csrf }: Context) {
  return () =>
    operator(project).PUT("/v1/flags/{name}/state", {
      params: { path: { name: flag } },
      headers: { "X-IoF-CSRF": csrf },
      body,
    });
}

/** One number a person should see before closing, and what it means. */
function Fact({ number, words, tone, children }: { number: number; words: string; tone?: "warn" | "crit"; children?: ReactNode }) {
  return (
    <li className="grid grid-cols-[3.5rem_1fr] gap-x-3 border-t border-line py-2.5">
      <b
        className={cn(
          "text-right text-xl leading-6 font-semibold tabular-nums",
          tone === "warn" && "text-warn",
          tone === "crit" && "text-crit",
        )}
      >
        {count(number)}
      </b>
      <div className="min-w-0 leading-6">
        <p className="font-medium">
          <span className="sr-only">{count(number)} </span>
          {words}
        </p>
        {children && <div className="text-xs leading-normal text-ink-muted">{children}</div>}
      </div>
    </li>
  );
}

/** The numbers a dialog weighs against each other, all read when it opens, so that none moves
 * under the person or is of another time than the rest. `kept` adds what turning it on for
 * every device reaches, and `declares` who still declares it. */
function useNumbers(flag: Flag, reads: { kept: boolean; declares: boolean }, context: Context, enabled: boolean) {
  const { project } = context;
  return useQuery({
    ...ONCE,
    queryKey: [PREVIEW, project, flag.name, "numbers", reads],
    enabled,
    queryFn: async () => {
      const [status, stale, reach] = await Promise.all([
        readStatus(flag.name, project),
        reads.declares ? readDeclared(project) : undefined,
        // Turning it on for all devices reaches every device that has checked in.
        reads.kept ? readReach(flag.name, { change: "set", value: "on" }, context) : undefined,
      ]);
      return { status, declared: stale?.flags.find(({ name }) => name === flag.name), every: reach?.devices ?? 0 };
    },
  });
}

/** What closing with this outcome does, in numbers. A line of no devices is left out. */
function Effects({ flag, outcome, context, readsDevices }: { flag: Flag; outcome: Outcome; context: Context; readsDevices: boolean }) {
  const kept = outcome === "kept";
  const numbers = useNumbers(flag, { kept, declares: true }, context, readsDevices);

  if (!readsDevices) return <p className="text-ink-muted">You can't see devices, so there are no numbers to show.</p>;
  if (numbers.error) return <Failure message={numbers.error.message} />;
  if (!numbers.data) return <p className="text-ink-muted">Counting devices…</p>;

  const { status, declared, every } = numbers.data;
  const { on_for, on_trial, not_yet_reported, reverted } = status;
  const { declaring, versions } = declared ?? { declaring: 0, versions: [] };
  const more = kept ? Math.max(0, every - on_for) : 0;
  const disabled = flag.disabled !== null;
  const facts = kept
    ? [more, reverted.devices, on_trial, not_yet_reported, declaring]
    : [on_for, declaring];

  return (
    <>
      {facts.every((number) => number === 0) && <p className="border-t border-line py-2.5">No device is affected.</p>}
      <ul>
        {kept && more > 0 && (
          <Fact number={more} words={disabled ? `more ${devicesWord(more)} once it is enabled` : `more ${devicesWord(more)} turned on`}>
            {disabled
              ? "The flag is disabled, so nothing turns on until it is enabled."
              : `Beyond the ${count(on_for)} it is on for now, whatever its settings say.`}
            {reverted.devices > 0 && ` Counts the ${count(reverted.devices)} that reverted it, below.`}
          </Fact>
        )}
        {!kept && on_for > 0 && (
          <Fact number={on_for} words={`${devicesWord(on_for)} turned off`} tone="warn">
            Each turns it off at its next check-in.
          </Fact>
        )}
        {kept && reverted.devices > 0 && (
          <Fact number={reverted.devices} words={`${devicesWord(reverted.devices)} reverted it`} tone="crit">
            They keep it off only while their firmware has the check. Firmware without the check runs the behaviour on them,
            with no automatic revert.
          </Fact>
        )}
        {kept && on_trial > 0 && (
          <Fact number={on_trial} words={`${devicesWord(on_trial)} still on trial`} tone="warn">
            The behaviour is not proven on {on_trial === 1 ? "it" : "them"} yet.
          </Fact>
        )}
        {kept && not_yet_reported > 0 && (
          <Fact number={not_yet_reported} words={`${devicesWord(not_yet_reported)} on, not yet reported`} tone="warn">
            Nothing says the behaviour works on {not_yet_reported === 1 ? "it" : "them"}.
          </Fact>
        )}
        {declaring > 0 && (
          <Fact number={declaring} words={`${devicesWord(declaring)} still ${declaring === 1 ? "declares" : "declare"} it`}>
            <p className="mb-1">Until a device has new firmware it still asks for the flag, and is told {kept && !disabled ? "on" : "off"}.</p>
            <Versions versions={versions} />
          </Fact>
        )}
      </ul>
    </>
  );
}

/** The person picks what became of the behaviour, reads what that does, then closes. */
export function CloseFlag(props: Context & { flag: Flag; readsDevices: boolean; mayKeep: boolean }) {
  const { flag, readsDevices, mayKeep, project, onClose } = props;
  const [outcome, setOutcome] = useState<Outcome>();
  const making = useMake(onClose);
  return (
    <Dialog title={`Close ${flag.name}`} project={project} onClose={onClose} className="w-[min(560px,94%)]">
      <p className="text-ink-muted">
        What became of the behaviour? Either way the flag's check then comes out of the firmware, and the flag stays on record.
      </p>
      <fieldset className="my-3.5 grid gap-2.5 sm:grid-cols-2">
        <legend className="sr-only">Outcome</legend>
        {(["kept", "dropped"] as const).map((each) => {
          const barred = each === "kept" && !mayKeep;
          return (
            <label
              key={each}
              className={cn(
                "flex cursor-pointer gap-2.5 rounded-lg border border-line p-3 has-checked:border-primary has-checked:bg-surface-hover has-checked:ring-1 has-checked:ring-primary",
                barred ? "cursor-default opacity-50" : "hover:border-primary",
              )}
            >
              <input
                type="radio"
                name="outcome"
                className="mt-1 self-start accent-primary"
                data-start={(!barred && (each === "kept" || !mayKeep)) || undefined}
                disabled={barred}
                checked={outcome === each}
                onChange={() => setOutcome(each)}
              />
              <span>
                <b className="block font-semibold">{OUTCOMES[each].title}</b>
                <span className="block text-xs text-ink-muted">
                  {barred ? "Needs the permission to set a flag for all devices." : OUTCOMES[each].says}
                </span>
              </span>
            </label>
          );
        })}
      </fieldset>
      <div aria-live="polite">
        {outcome && (
          <>
            <Effects flag={flag} outcome={outcome} context={props} readsDevices={readsDevices} />
            <p className="rounded-md bg-surface-muted px-3 py-2">
              <b className="font-semibold">Then</b> {OUTCOMES[outcome].then}
              {outcome === "kept" && " It runs there with no automatic revert."}
            </p>
            {!canReopen(outcome) && <p className="mt-2 text-xs text-warn">The server can't reopen a dropped flag yet, so this can't be undone.</p>}
          </>
        )}
      </div>
      <Failure message={making.failed} />
      <div className="mt-4 flex justify-end gap-2">
        <Button onClick={onClose}>Cancel</Button>
        <Button
          variant={outcome === "dropped" ? "danger" : "primary"}
          disabled={!outcome || making.busy}
          onClick={() => outcome && void making.make(move(flag.name, closeBody(outcome), props))}
        >
          {outcome ? OUTCOMES[outcome].button : "Close"}
        </Button>
      </div>
    </Dialog>
  );
}

/** Reopening a kept flag takes it from every device its settings leave out, which can be
 * most of them, so the number comes first. */
function TurnsOff({ flag, context, readsDevices }: { flag: Flag; context: Context; readsDevices: boolean }) {
  // A kept flag is on for all devices, so it turns off on those its settings leave out.
  const numbers = useNumbers(flag, { kept: true, declares: false }, context, readsDevices);
  const settings = targeting({ ...flag, state: "active", disabled: null });

  if (!readsDevices) return <p className="mt-2 text-ink-muted">You can't see devices, so there are no numbers to show.</p>;
  if (numbers.error) return <Failure message={numbers.error.message} />;
  if (!numbers.data) return <p className="mt-2 text-ink-muted">Counting devices…</p>;
  const off = flag.disabled ? 0 : Math.max(0, numbers.data.every - numbers.data.status.on_for);

  return (
    <ul className="mt-2">
      <Fact number={off} words={`${devicesWord(off)} turned off`} tone={off > 0 ? "warn" : undefined}>
        {flag.disabled ? "The flag is disabled, so it is off already." : "At their next check-in."} The flag returns to:{" "}
        <b className="font-semibold text-ink">{settings}</b>.
      </Fact>
    </ul>
  );
}

export function Reopen(props: Context & { flag: Flag; outcome: Outcome; readsDevices: boolean }) {
  const { flag, outcome, project, onClose } = props;
  const making = useMake(onClose);
  const possible = canReopen(outcome);
  return (
    <Dialog title={`Reopen ${flag.name}`} project={project} onClose={onClose}>
      <p>The flag is active again, and its settings decide what each device gets, as they did before it was closed.</p>
      {outcome === "kept" ? (
        <TurnsOff flag={flag} context={props} readsDevices={props.readsDevices} />
      ) : (
        <p className="mt-2 text-ink-muted">Devices they turn it on for get it again, if their firmware still has the check.</p>
      )}
      {!possible && (
        <p className="mt-2 rounded-md bg-warn-soft px-3 py-2 text-warn">The server can't reopen a dropped flag yet.</p>
      )}
      <Failure message={making.failed} />
      <div className="mt-4 flex justify-end gap-2">
        <Button data-start onClick={onClose}>
          Cancel
        </Button>
        <Button variant="primary" disabled={!possible || making.busy} onClick={() => void making.make(move(flag.name, REOPEN_BODY, props))}>
          Reopen
        </Button>
      </div>
    </Dialog>
  );
}

/** At the top of a closed flag's page: what became of it, what older firmware gets, who
 * still declares it and what is left to do. */
export function ClosedBanner(props: {
  flag: Flag;
  outcome: Outcome;
  counts: DeviceCounts | undefined;
  project: string | undefined;
  readsDevices: boolean;
}) {
  const { flag, outcome, counts, project, readsDevices } = props;
  const declared = useDeclared(flag.name, project, readsDevices);
  const disabled = flag.disabled !== null;
  const declaring = declared.data?.declaring;
  const reverted = counts?.reverted.devices ?? 0;
  return (
    <section
      aria-label={CLOSED[outcome]}
      className={cn("rounded-lg border border-l-4 border-line bg-surface", outcome === "kept" ? "border-l-good" : "border-l-ink-muted")}
    >
      <div className="grid gap-x-8 gap-y-3 px-4 py-3.5 md:grid-cols-[3fr_2fr]">
        <div>
          <h2 className="text-[17px] font-semibold">
            {CLOSED[outcome]}{" "}
            <span title={utc(flag.state_since)} className="text-xs font-normal text-ink-muted">
              {ago(flag.state_since)}
            </span>
          </h2>
          <p className="mt-1">
            {outcome === "kept" ? "The behaviour stays in the firmware. " : "The behaviour comes out of the firmware. "}
            <b className="font-semibold">{olderGets(outcome, disabled)}</b>
            {disabled && outcome === "kept" ? " until the flag is enabled." : " until the device updates."}
          </p>
          {outcome === "kept" && reverted > 0 && (
            <p className="mt-1.5 text-crit">
              {count(reverted)} {devicesWord(reverted)} reverted it. {reverted === 1 ? "It keeps" : "They keep"} it off only
              while the firmware has the check.
            </p>
          )}
        </div>
        {readsDevices && (
          <div>
            {declaring === undefined ? (
              <p className="text-ink-muted">{declared.error?.message ?? "Counting devices…"}</p>
            ) : declaring === 0 ? (
              <p className="font-medium">No device declares it any more.</p>
            ) : (
              <>
                <p className="mb-1 font-medium">
                  {count(declaring)} {devicesWord(declaring)} still {declaring === 1 ? "declares" : "declare"} it
                </p>
                <Versions versions={declared.data!.versions} />
              </>
            )}
          </div>
        )}
      </div>
      <p className="border-t border-line px-4 py-2.5">
        <b className="font-semibold">Next:</b>{" "}
        {outcome === "kept"
          ? "remove the flag's check from the firmware and keep the behaviour."
          : "remove the flag's check from the firmware and delete the behaviour."}
      </p>
    </section>
  );
}
