/** Editing a whole set of a flag's values, such as its limits. Saving replaces all of them, so
 * the form starts from the flag as the server has it when the dialog opens, and is held once
 * another person changes them (design/ui.md, "Changes and confirmation"). */
import { useQuery } from "@tanstack/react-query";
import { Fragment, useState, type ReactNode } from "react";

import { answered, operator } from "../api/client.ts";
import { Dialog, Failure, type Context } from "../components/dialog.tsx";
import { Button } from "../components/ui/button.tsx";
import type { Flag } from "./describe.ts";

/** One flag, as its page reads it. */
export const flagQuery = (name: string, project: string | undefined) => ({
  queryKey: ["flag", project, name],
  queryFn: () => answered(operator(project).GET("/v1/flags/{name}", { params: { path: { name } } })),
});

/** What a form is given to hold its change while what it replaces is not what it started from. */
export interface Held<Values> {
  replaces: Values;
  onReload: () => void;
}

export function Editing<Values>(
  props: Context & {
    name: string;
    title: string;
    values: (flag: Flag) => Values;
    /** The form: what it starts from, and what its `ChangeDialog` takes to hold the change. */
    children: (before: Values, held: Held<Values>) => ReactNode;
  },
) {
  const { name, title, values, children, project, onClose } = props;
  // The page reads it again on its timer, which this hears.
  const read = useQuery({ ...flagQuery(name, project), refetchOnMount: "always", refetchInterval: false });
  const [started, setStarted] = useState<{ from: Values; times: number }>();
  if (!started && read.isSuccess && read.isFetchedAfterMount) setStarted({ from: values(read.data), times: 1 });
  if (!started) {
    return (
      <Dialog title={title} project={project} onClose={onClose}>
        {read.isError ? <Failure message={read.error.message} /> : <p>Loading…</p>}
        <div className="mt-4 flex justify-end">
          <Button data-start onClick={onClose}>
            Cancel
          </Button>
        </div>
      </Dialog>
    );
  }
  const now = read.data ? values(read.data) : started.from;
  const onReload = () => setStarted({ from: now, times: started.times + 1 });
  return <Fragment key={started.times}>{children(started.from, { replaces: now, onReload })}</Fragment>;
}
