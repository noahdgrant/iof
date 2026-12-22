/** The bar at the top of a flag's page: how far the flag reaches, from IoF's own states, and
 * the next step from there, which opens a dialog the page has already (design/ui.md, "A flag's
 * page"). */
import { useQuery } from "@tanstack/react-query";
import { Ban, Clock, Snowflake } from "lucide-react";

import { answered, type Session } from "../api/client.ts";
import { Ago } from "../components/ago.tsx";
import { ChangeButton } from "../components/change-button.tsx";
import { Button } from "../components/ui/button.tsx";
import { ago } from "../lib/ago.ts";
import { cn } from "../lib/cn.ts";
import { count, devicesWord } from "../lib/count.ts";
import { may as holds } from "../lib/person.ts";
import { utc } from "../lib/time.ts";
import { act, isLive, type Schedule } from "../schedules/schedule.ts";
import type { DeviceCounts } from "./cells.tsx";
import { useDeclared } from "./declared.tsx";
import type { Flag } from "./describe.ts";
import { reachOf, STAGES, type Offers, type Stage, type Step } from "./reach-stage.ts";

const NAMES: Record<Stage, string> = {
  none: "No devices",
  groups: "Some groups",
  percent: "A percentage",
  every: "Every device",
  closed: "Closed",
};

/** The live schedule of the flag, where the rollout schedules plugin is on and the person may
 * read schedules: the one for all devices first, then a running one. A failed read leaves the
 * bar as it would be without the plugin. */
export function useFlagSchedule(flag: Flag | undefined, session: Session | undefined, project: string | undefined) {
  const read = useQuery({
    queryKey: ["schedules", project],
    // Read again on the page's interval, as every read is by default (main.tsx), so a
    // schedule's step stays current.
    enabled: Boolean(session?.schedules && holds(session, "devices.read") && flag?.state === "active"),
    queryFn: () => answered(act<{ schedules: Schedule[] }>(project, session!.csrf, "list", {})),
  });
  if (read.isPending && read.fetchStatus !== "idle") return { live: undefined, loading: true };
  if (!read.isSuccess || !flag) return undefined;
  const live = read.data.schedules.filter((each) => each.flag === flag.name && isLive(each));
  const rank = (each: Schedule) => (each.group === null ? 0 : 2) + (each.state === "running" ? 0 : 1);
  return { live: [...live].sort((one, other) => rank(one) - rank(other))[0], loading: false };
}

/** What colours the reached part of the bar. */
function toneOf(flag: Flag) {
  // Disabled wins over how it was closed: it is off on every device either way.
  if (flag.disabled) return "disabled";
  if (flag.state === "kept") return "kept";
  if (flag.state === "dropped") return "dropped";
  return flag.frozen ? "frozen" : "active";
}
type Tone = ReturnType<typeof toneOf>;

const RAIL: Record<Tone, string> = {
  active: "bg-primary",
  frozen: "bg-primary",
  disabled: "bg-[repeating-linear-gradient(135deg,var(--crit)_0_3px,var(--crit-soft)_3px_6px)]",
  kept: "bg-good",
  dropped: "bg-ink-muted",
};
const NODE: Record<Tone, string> = {
  active: "border-primary bg-primary",
  frozen: "border-primary bg-primary",
  disabled: "border-crit bg-surface",
  kept: "border-good bg-good",
  dropped: "border-ink-muted bg-ink-muted",
};
const EDGE: Record<Tone, string> = {
  active: "border-l-primary",
  frozen: "border-l-primary",
  disabled: "border-l-crit",
  kept: "border-l-good",
  dropped: "border-l-ink-muted",
};

function StageItem(props: { stage: Stage; at: number; current: number; tone: Tone; flag: Flag; counts: DeviceCounts | undefined }) {
  const { stage, at, current, tone, flag, counts } = props;
  const where = at < current ? "past" : at === current ? "current" : "future";
  const last = at === STAGES.length - 1;
  const sub = stage === "closed" ? (flag.state === "active" ? "kept or dropped" : flag.state) : undefined;
  const on = counts?.on_for;
  return (
    <li aria-current={where === "current" ? "step" : undefined} className="relative pb-2.5 pl-7 sm:pt-[22px] sm:pr-1.5 sm:pb-0 sm:pl-0">
      {!last && (
        <span
          aria-hidden="true"
          className={cn(
            "absolute top-2 -bottom-2 left-1.5 w-1 sm:top-2 sm:right-0 sm:bottom-auto sm:left-2 sm:h-1 sm:w-auto",
            where === "past"
              ? RAIL[tone]
              : tone === "frozen" && where === "future"
                ? "bg-[repeating-linear-gradient(180deg,var(--primary)_0_3px,transparent_3px_7px)] opacity-45 sm:bg-[repeating-linear-gradient(90deg,var(--primary)_0_3px,transparent_3px_7px)]"
                : "bg-surface-muted",
          )}
        />
      )}
      {where === "current" ? (
        <span
          aria-hidden="true"
          className={cn(
            "absolute -top-[3px] -left-[3px] z-10 size-[22px] rounded-full border-2",
            NODE[tone],
            tone !== "disabled" && "ring-4 ring-primary/20",
            tone === "kept" && "ring-good/20",
          )}
        >
          <span className={cn("absolute", tone === "disabled" ? "inset-[4px] rounded-[1px] bg-crit" : "inset-[3px] rounded-full bg-on-primary")} />
        </span>
      ) : (
        <span
          aria-hidden="true"
          className={cn("absolute top-0.5 left-0 z-10 size-4 rounded-full border-2", where === "past" ? NODE[tone] : "border-state-waiting bg-surface")}
        />
      )}
      <span className={cn("block leading-snug font-medium", where === "future" ? "text-ink-muted" : "text-ink", where === "current" && "font-semibold")}>
        {NAMES[stage]}
        {sub && <span className="block text-xs font-normal text-ink-muted">{sub}</span>}
        {where === "past" && <span className="sr-only">, passed</span>}
      </span>
      {where === "current" && on !== undefined && stage !== "closed" && (
        <span className="mt-0.5 block text-xs">
          <b className="text-[15px] font-semibold tabular-nums">{count(on)}</b> {devicesWord(on)} {tone === "frozen" ? "kept on" : "on"}
        </span>
      )}
    </li>
  );
}

/** The step only the bar offers, which it offers to the palette too, as the schedules page
 * names it (design/ui/decisions/2026-12-14-command-palette.md). The others are the header's,
 * a rule's or, for pausing and resuming a schedule, the Schedules section's, which names whom
 * each schedule is for, and they offer them already. */
const OFFERS: Partial<Record<Step["id"], string>> = {
  "create-schedule": "Create schedule",
};

function StepButton({ step, flag, primary, onStep }: { step: Step; flag: Flag; primary: boolean; onStep: (step: Step) => void }) {
  const variant = primary ? "primary" : step.warning ? "warning" : "secondary";
  const className = cn(!primary && "min-h-7 px-2.5 py-0.5 text-xs");
  const words = (
    <>
      {step.words}
      {step.note && <small className="font-normal opacity-85">{step.note}</small>}
    </>
  );
  const offer = OFFERS[step.id];
  if (offer) {
    return (
      <ChangeButton offer={offer} of={flag.name} variant={variant} className={className} onClick={() => onStep(step)}>
        {words}
      </ChangeButton>
    );
  }
  return (
    <Button
      variant={variant}
      // The header offers it under the same words, so the flag's name tells this one apart,
      // as it does in the list of flags.
      aria-label={step.named ? `${step.words} ${flag.name}` : undefined}
      className={className}
      onClick={() => onStep(step)}
    >
      {words}
    </Button>
  );
}

export function ReachBar(props: {
  flag: Flag;
  offers: Offers;
  counts: DeviceCounts | undefined;
  project: string | undefined;
  readsDevices: boolean;
  onStep: (step: Step) => void;
}) {
  const { flag, counts, project, readsDevices, onStep } = props;
  // How many devices still run firmware with a closed flag's check, as its banner reads it.
  const declared = useDeclared(flag.name, project, readsDevices && flag.state !== "active");
  const offers = { ...props.offers, declaring: flag.state === "active" ? undefined : declared.data?.declaring };
  const reach = reachOf(flag, offers);
  const tone = toneOf(flag);
  const current = STAGES.indexOf(reach.stage);
  const { held } = reach;
  return (
    <section
      aria-label="Reach"
      className={cn("grid rounded-lg border border-l-4 border-line bg-surface md:grid-cols-[minmax(0,3fr)_minmax(260px,2fr)]", EDGE[tone])}
    >
      <div className="min-w-0 px-4 py-3.5">
        <div className="mb-3 flex flex-wrap items-baseline gap-x-2.5 gap-y-1">
          <h2 className="text-[15px] font-semibold">
            {reach.title}
            {flag.state !== "active" && <span title={utc(flag.state_since)}>, {ago(flag.state_since)}</span>}
          </h2>
          <span className="text-xs text-ink-muted">How far it reaches, from IoF's own states</span>
        </div>
        <ol aria-label="Stages" className="grid grid-cols-1 sm:grid-cols-5">
          {STAGES.map((stage, at) => (
            <StageItem key={stage} stage={stage} at={at} current={current} tone={tone} flag={flag} counts={counts} />
          ))}
        </ol>
        {held && (
          <p className={cn("mt-3 flex items-start gap-2 rounded-md px-2.5 py-[7px] text-[12.5px]", held.kind === "frozen" ? "bg-primary/10" : "bg-crit-soft")}>
            {held.kind === "frozen" ? (
              <Snowflake aria-hidden="true" className="mt-px size-4 flex-none text-primary" />
            ) : (
              <Ban aria-hidden="true" className="mt-px size-4 flex-none text-crit" />
            )}
            <span>
              <b className="font-semibold">{held.kind === "frozen" ? "Frozen" : "Disabled"}</b> by {held.by},{" "}
              <Ago at={held.at} className="text-[12.5px] text-ink" />. {held.says}
            </span>
          </p>
        )}
        {reach.schedule && (
          <p className="mt-3 flex items-start gap-2 rounded-md bg-surface-muted px-2.5 py-[7px] text-[12.5px]">
            <Clock aria-hidden="true" className="mt-px size-4 flex-none" />
            <span>{reach.schedule}</span>
          </p>
        )}
      </div>
      <div className="flex flex-col gap-2 rounded-b-lg border-t border-line bg-surface-muted/35 px-4 py-3.5 md:rounded-r-lg md:rounded-bl-none md:border-t-0 md:border-l">
        <p className="text-xs font-medium text-ink-muted">{reach.primary || reach.pending ? "Next step" : "Next"}</p>
        <p>{reach.why}</p>
        {/* The slot of the step to come, held while the schedules are read. */}
        {reach.pending && <div aria-hidden="true" className="min-h-8" />}
        {reach.primary && (
          <div className="flex flex-col items-start">
            <StepButton step={reach.primary} flag={flag} primary onStep={onStep} />
          </div>
        )}
        {reach.more.length > 0 && (
          <div role="group" aria-label="Other steps" className="flex flex-wrap gap-1">
            {reach.more.map((step) => (
              <StepButton key={step.id} step={step} flag={flag} primary={false} onStep={onStep} />
            ))}
          </div>
        )}
      </div>
    </section>
  );
}
