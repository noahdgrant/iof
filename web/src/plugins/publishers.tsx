/** The publishers whose signature lets a plugin in from a URL or a release
 * (design/plugin-sources.md). */
import { useEffect, useState } from "react";

import { operator } from "../api/client.ts";
import { ChangeButton } from "../components/change-button.tsx";
import { ChangeDialog, Dialog, type Context } from "../components/dialog.tsx";
import { field, Labelled } from "../components/form.tsx";
import { SectionHeading } from "../components/page-heading.tsx";
import { RowMenu } from "../components/row-menu.tsx";
import { Button } from "../components/ui/button.tsx";
import { Table, TableCell, TableHead } from "../components/ui/table.tsx";
import { cn } from "../lib/cn.ts";
import type { Publisher } from "./describe.ts";
import { fingerprint } from "./files.ts";
import { usePublishers } from "./reads.ts";

/** Trusts a publisher, once the fingerprint of its key has been shown to be compared with
 * the one the publisher gives (IOF-309). */
function AddPublisher({ csrf, onClose }: Context) {
  const [typed, setTyped] = useState("");
  const [key, setKey] = useState("");
  const [found, setFound] = useState<{ key: string; print: string | undefined }>();
  useEffect(() => {
    let current = true;
    void fingerprint(key).then((print) => current && setFound({ key, print }));
    return () => {
      current = false;
    };
  }, [key]);
  // The fingerprint of a key typed before is not this one's.
  const print = found?.key === key ? found.print : undefined;
  const wrong = key.trim() !== "" && found?.key === key && print === undefined;
  return (
    <ChangeDialog
      title="Trust a publisher"
      project={undefined}
      onClose={onClose}
      className="w-[min(540px,94%)]"
      label="Trust"
      ready={typed.trim() !== "" && print !== undefined}
      change={() =>
        operator(undefined).POST("/v1/publishers", {
          headers: { "X-IoF-CSRF": csrf },
          body: { name: typed.trim(), key: key.trim(), fingerprint: print! },
        })
      }
    >
      <Labelled label="Name">
        <input
          data-start
          required
          autoComplete="off"
          spellCheck={false}
          placeholder="acme"
          className={field}
          value={typed}
          onChange={(event) => setTyped(event.target.value)}
        />
      </Labelled>
      <Labelled label="Public key, the second line of its minisign.pub">
        <input required autoComplete="off" spellCheck={false} className={cn(field, "font-mono")} value={key} onChange={(event) => setKey(event.target.value)} />
      </Labelled>
      <div aria-live="polite" className="min-h-16">
        {wrong && <p className="text-crit">That is not a minisign public key.</p>}
        {print && (
          <>
            <p>Check that the publisher gives this fingerprint:</p>
            <p className="mt-1 rounded-md bg-surface-muted px-2.5 py-1.5 font-mono text-xs break-all">{print}</p>
            <p className="mt-2">Any plugin signed with this key can then be installed from a URL or a release.</p>
          </>
        )}
      </div>
    </ChangeDialog>
  );
}

function RemovePublisher(props: Context & { publisher: Publisher; onRemoved: (plugins: string[]) => void }) {
  const { publisher, csrf, onClose, onRemoved } = props;
  return (
    <ChangeDialog
      title={`Stop trusting ${publisher.name}`}
      project={undefined}
      onClose={onClose}
      label="Remove"
      danger
      change={() =>
        operator(undefined).DELETE("/v1/publishers/{name}", {
          params: { path: { name: publisher.name } },
          headers: { "X-IoF-CSRF": csrf },
        })
      }
      onDone={({ plugins }) => onRemoved(plugins)}
    >
      <p>Nothing more it signed can be installed or updated. Plugins it signed stay installed, and keep running.</p>
    </ChangeDialog>
  );
}

type Ask = { kind: "add" } | { kind: "remove"; publisher: Publisher } | { kind: "removed"; publisher: Publisher; plugins: string[] };

export function Publishers({ project, csrf }: Omit<Context, "onClose">) {
  const { data, error } = usePublishers(true);
  const [asked, ask] = useState<Ask>();
  const context = { project, csrf, onClose: () => ask(undefined) };
  return (
    <>
      <div className="flex items-end gap-2.5">
        <div className="mr-auto">
          <SectionHeading>Trusted publishers</SectionHeading>
          <p className="text-xs text-ink-muted">A plugin from a URL or a release is installed only when one of these signed it.</p>
        </div>
        <ChangeButton offer="Add publisher" onClick={() => ask({ kind: "add" })}>
          Add
        </ChangeButton>
      </div>
      {error && <p role="alert">{error.message}</p>}
      {data && (
        <div className="rounded-lg border border-line bg-surface">
          {data.length === 0 ? (
            <p className="px-3 py-4">No publisher is trusted yet.</p>
          ) : (
            <Table aria-label="Trusted publishers" className="min-w-[40rem] [&_tr:last-child>td]:border-b-0">
              <colgroup>
                <col width="22%" />
                <col />
                <col width="52px" />
              </colgroup>
              <thead>
                <tr>
                  <TableHead scope="col">Publisher</TableHead>
                  <TableHead scope="col">Fingerprint of its key</TableHead>
                  <TableHead scope="col">
                    <span className="sr-only">Changes</span>
                  </TableHead>
                </tr>
              </thead>
              <tbody>
                {data.map((publisher) => (
                  <tr key={publisher.fingerprint} className="hover:bg-surface-hover">
                    <TableCell>
                      <span className="block truncate font-semibold" title={publisher.name}>
                        {publisher.name}
                      </span>
                      {publisher.built_in && <span className="text-xs text-ink-muted">Built in</span>}
                    </TableCell>
                    <TableCell className="font-mono text-xs break-all">{publisher.fingerprint}</TableCell>
                    <TableCell>
                      <RowMenu
                        of={publisher.name}
                        changes={publisher.built_in ? [] : [{ label: "Remove", danger: true, onSelect: () => ask({ kind: "remove", publisher }) }]}
                      />
                    </TableCell>
                  </tr>
                ))}
              </tbody>
            </Table>
          )}
        </div>
      )}
      {asked?.kind === "add" && <AddPublisher {...context} />}
      {asked?.kind === "remove" && (
        <RemovePublisher
          {...context}
          publisher={asked.publisher}
          // The plugins that stay are news only where there are some.
          onRemoved={(plugins) => ask(plugins.length > 0 ? { kind: "removed", publisher: asked.publisher, plugins } : undefined)}
        />
      )}
      {asked?.kind === "removed" && (
        <Dialog title={`${asked.publisher.name} is no longer trusted`} onClose={context.onClose}>
          <p>
            It signed {asked.plugins.join(", ")}, which {asked.plugins.length === 1 ? "stays" : "stay"} installed.
          </p>
          <div className="mt-4 flex justify-end">
            <Button data-start variant="primary" onClick={context.onClose}>
              Done
            </Button>
          </div>
        </Dialog>
      )}
    </>
  );
}
