/** Closing a flag, reopening it, and what a closed flag's page says (design/lifecycle.md).
 * Closing is never refused for what devices have not proven, so the dialog says it first. */
import { useState, type ReactNode } from "react";

import { operator } from "../api/client.ts";
import { Dialog, Failure, useMake, type Context } from "../components/dialog.tsx";
import { Button } from "../components/ui/button.tsx";
import { ago } from "../lib/ago.ts";
import { cn } from "../lib/cn.ts";
import { count, devicesWord } from "../lib/count.ts";
import { utc } from "../lib/time.ts";
import type { DeviceCounts } from "./cells.tsx";
import { useDeclared, Versions } from "./declared.tsx";
import { targeting, type Flag } from "./describe.ts";
import { useReach } from "./dialogs.tsx";
import { CLOSED, olderGets, type Lifecycle, type Outcome } from "./lifecycle.ts";
import { limited } from "./limits.ts";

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
function move(flag: string, state: Lifecycle, { project, csrf }: Context) {
  return () =>
    operator(project).PUT("/v1/flags/{name}/state", {
      params: { path: { name: flag } },
      headers: { "X-IoF-CSRF": csrf },
      body: { state },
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

/** What each count means for a move to each state. */
const MEANS = {
  kept: {
    on: "Whatever its settings say.",
    reverted:
      "They keep it off only while their firmware has the check. Firmware without the check runs the behaviour on them, with no automatic revert.",
    trial: "The behaviour is not proven there yet.",
    unreported: "Nothing says yet that the behaviour works there.",
    declared: "gets it on",
  },
  dropped: {
    on: undefined,
    reverted: "The behaviour is off there already.",
    trial: "The behaviour was not proven there.",
    unreported: "Nothing says that the behaviour worked there.",
    declared: "gets it off",
  },
  active: {
    on: undefined,
    reverted: "It stays off there until it is retried.",
    trial: "The behaviour is not proven there yet.",
    unreported: "Nothing says yet that the behaviour works there.",
    declared: "its settings decide",
  },
} as const;

/** What a move to the state `to` does, in numbers (IOF-266). A line of no devices is left out. */
function Effects(props: { flag: Flag; to: Lifecycle; preview: ReturnType<typeof useReach>; readsDevices: boolean }) {
  const { flag, to, preview, readsDevices } = props;
  if (preview.error) return <Failure message={preview.error.message} />;
  if (!readsDevices) return <p className="mb-2 text-ink-muted">You can't see devices, so there are no numbers to show.</p>;
  const effect = preview.data?.effect;
  if (!effect) return <p className="text-ink-muted">Counting devices…</p>;

  const { turns_on, turns_off, reverted, on_trial, not_yet_reported, declaring, versions } = effect;
  const means = MEANS[to];
  const told = flag.disabled && to !== "dropped" ? "gets it off" : means.declared;
  // Only a kept behaviour runs on in firmware that cannot revert it.
  const risk = to === "kept";
  return (
    <>
      {turns_on === 0 && turns_off === 0 && <p className="border-t border-line py-2.5 font-medium">No device is turned on or off.</p>}
      <ul>
        {turns_off > 0 && (
          <Fact number={turns_off} words={`${devicesWord(turns_off)} turned off`} tone="warn">
            At {turns_off === 1 ? "its" : "their"} next check-in.
          </Fact>
        )}
        {turns_on > 0 && (
          <Fact number={turns_on} words={`${to === "kept" ? "more " : ""}${devicesWord(turns_on)} turned on`}>
            {means.on ?? `At ${turns_on === 1 ? "its" : "their"} next check-in.`}
            {to === "kept" && limited(flag.limits) && " Its limits still leave devices out."}
          </Fact>
        )}
        {reverted > 0 && (
          <Fact number={reverted} words={`${devicesWord(reverted)} reverted it`} tone={risk ? "crit" : undefined}>
            {means.reverted}
          </Fact>
        )}
        {on_trial > 0 && (
          <Fact number={on_trial} words={`${devicesWord(on_trial)} still on trial`} tone={risk ? "warn" : undefined}>
            {means.trial}
          </Fact>
        )}
        {not_yet_reported > 0 && (
          <Fact number={not_yet_reported} words={`${devicesWord(not_yet_reported)} on, not yet reported`} tone={risk ? "warn" : undefined}>
            {means.unreported}
          </Fact>
        )}
        {declaring > 0 && (
          <Fact number={declaring} words={`${devicesWord(declaring)} still ${declaring === 1 ? "declares" : "declare"} it`}>
            <p className="mb-1">Until a device has new firmware it still asks for the flag, and {told}.</p>
            <Versions versions={versions} />
          </Fact>
        )}
      </ul>
    </>
  );
}

/** What closing with the picked outcome does, and what is left to do after it. */
function Closing({ flag, outcome, context, readsDevices }: { flag: Flag; outcome: Outcome; context: Context; readsDevices: boolean }) {
  const preview = useReach(flag.name, { change: "close", outcome }, context);
  return (
    <>
      <Effects flag={flag} to={outcome} preview={preview} readsDevices={readsDevices} />
      {outcome === "kept" && flag.disabled && (
        <p className="border-t border-line py-2.5 text-warn">
          It is disabled, so it stays off until it is enabled. It is then on for every device that declares it.
        </p>
      )}
      <p className="rounded-md bg-surface-muted px-3 py-2">
        <b className="font-semibold">Then</b> {OUTCOMES[outcome].then}
        {outcome === "kept" && " It runs there with no automatic revert."}
      </p>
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
        {outcome && <Closing flag={flag} outcome={outcome} context={props} readsDevices={readsDevices} />}
      </div>
      <Failure message={making.failed} />
      <div className="mt-4 flex justify-end gap-2">
        <Button onClick={onClose}>Cancel</Button>
        <Button
          variant={outcome === "dropped" ? "danger" : "primary"}
          disabled={!outcome || making.busy}
          onClick={() => outcome && void making.make(move(flag.name, outcome, props))}
        >
          {outcome ? OUTCOMES[outcome].button : "Close"}
        </Button>
      </div>
    </Dialog>
  );
}

/** Reopening a kept flag takes it from every device its settings leave out, which can be
 * most of them, so the number comes first. */
export function Reopen(props: Context & { flag: Flag; readsDevices: boolean }) {
  const { flag, readsDevices, project, onClose } = props;
  const making = useMake(onClose);
  const preview = useReach(flag.name, { change: "reopen" }, props);
  const settings = targeting({ ...flag, state: "active", disabled: null });
  return (
    <Dialog title={`Reopen ${flag.name}`} project={project} onClose={onClose} className="w-[min(560px,94%)]">
      <div aria-live="polite">
        <Effects flag={flag} to="active" preview={preview} readsDevices={readsDevices} />
      </div>
      <p className="border-t border-line pt-2.5">
        Its settings decide what each device gets again, from its next check-in: <b className="font-semibold">{settings}</b>.
        {flag.disabled && " It is disabled, so it stays off until it is enabled."}
      </p>
      <Failure message={making.failed} />
      <div className="mt-4 flex justify-end gap-2">
        <Button data-start onClick={onClose}>
          Cancel
        </Button>
        <Button variant="primary" disabled={!preview.isSuccess || making.busy} onClick={() => void making.make(move(flag.name, "active", props))}>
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
