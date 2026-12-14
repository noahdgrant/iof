/** Installing a plugin, from its file or from where it is published. */
import { useNavigate } from "@tanstack/react-router";
import { useState } from "react";

import { operator } from "../api/client.ts";
import { ChangeDialog, NotSent, type Context } from "../components/dialog.tsx";
import { field, Labelled } from "../components/form.tsx";
import { cn } from "../lib/cn.ts";
import { base64 } from "./files.ts";
import { LimitBoxes, limitsOf, type LimitsDraft } from "./limits.tsx";

const FROM = { file: "A file", source: "A URL or a release" };

const picker = cn(field, "cursor-pointer file:mr-3 file:cursor-pointer file:border-0 file:bg-transparent file:font-medium file:text-primary");

/** Reads a chosen file. The browser refuses one that was changed, moved or deleted since. */
async function read(file: File, how: (file: File) => Promise<string>): Promise<string> {
  try {
    return await how(file);
  } catch {
    throw new NotSent(`The file ${file.name} can't be read. Choose it again.`);
  }
}

/** Installs a plugin, then shows its page, where it is granted what it needs. */
export function InstallPlugin({ project, csrf, onClose }: Context) {
  const navigate = useNavigate();
  const [from, setFrom] = useState<keyof typeof FROM>("file");
  const [component, setComponent] = useState<File>();
  const [signature, setSignature] = useState<File>();
  const [source, setSource] = useState("");
  const [name, setName] = useState("");
  const [drafted, setDrafted] = useState<LimitsDraft>({ memory: "", time: "" });
  const limits = limitsOf(drafted);
  const given = from === "file" ? component !== undefined : source.trim() !== "";
  return (
    <ChangeDialog
      title="Install a plugin"
      project={undefined}
      onClose={onClose}
      className="w-[min(540px,94%)]"
      label="Install"
      ready={given && limits !== undefined}
      change={async () =>
        operator(undefined).POST("/v1/plugins", {
          headers: { "X-IoF-CSRF": csrf },
          body: {
            ...(from === "file"
              ? { component: await read(component!, base64), signature: signature ? await read(signature, (file) => file.text()) : null }
              : { source: source.trim() }),
            ...(name.trim() && { name: name.trim() }),
            ...limits,
          },
        })
      }
      goTo={(plugin) => navigate({ to: "/plugins/$name", params: { name: plugin.name }, search: { project } })}
    >
      <p className="mb-3 text-ink-muted">A new plugin is off, and may do nothing until you grant it something.</p>
      <fieldset className="mb-3 flex flex-wrap gap-x-5 gap-y-1">
        <legend className="sr-only">Install from</legend>
        {(Object.keys(FROM) as (keyof typeof FROM)[]).map((each) => (
          <label key={each} className="flex cursor-pointer items-center gap-2">
            <input
              type="radio"
              name="from"
              className="accent-primary"
              data-start={each === from || undefined}
              checked={from === each}
              onChange={() => setFrom(each)}
            />
            {FROM[each]}
          </label>
        ))}
      </fieldset>
      {from === "file" ? (
        <>
          <Labelled label="Component, a .wasm file">
            <input type="file" accept=".wasm,application/wasm" className={picker} onChange={(event) => setComponent(event.target.files?.[0])} />
          </Labelled>
          <Labelled label="Its signature, a .minisig file (optional)">
            <input type="file" accept=".minisig" className={picker} onChange={(event) => setSignature(event.target.files?.[0])} />
          </Labelled>
          {component && !signature && <p className="-mt-1.5 mb-3 font-medium">Unsigned: nothing shows who made this file.</p>}
        </>
      ) : (
        <>
          <Labelled label="https URL, or release as github:owner/repo@version">
            <input
              autoComplete="off"
              spellCheck={false}
              placeholder="github:acme/watch@1.2.0"
              className={cn(field, "font-mono")}
              value={source}
              onChange={(event) => setSource(event.target.value)}
            />
          </Labelled>
          <p className="-mt-1.5 mb-3 text-xs text-ink-muted">A publisher you trust must have signed it.</p>
        </>
      )}
      <Labelled label="Name (optional)">
        <input
          autoComplete="off"
          spellCheck={false}
          placeholder="The name it declares"
          className={field}
          value={name}
          onChange={(event) => setName(event.target.value)}
        />
      </Labelled>
      <LimitBoxes draft={drafted} onChange={setDrafted} />
    </ChangeDialog>
  );
}
