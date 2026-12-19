/** A guide's code block: its language, a button that copies it, and its tokens in the colours
 * of the theme, or a Mermaid diagram drawn once the library has loaded (design/ui.md,
 * "Guides"). What is copied is the text of the server's parts, never markup. */
import { Check, Copy } from "lucide-react";
import { type ReactNode, type RefObject, useEffect, useId, useRef, useState } from "react";

import { runs } from "./highlight.ts";
import type { Node } from "./parts.ts";
import { textOf } from "./parts.ts";

/** The language a block's fence names, which the server puts on its `code`. */
export function languageOf(pre: Node): string | undefined {
  const [code] = pre.children;
  return typeof code === "object" && code.tag === "code" ? code.lang : undefined;
}

/** What copying a block puts on the clipboard: its text, as the server's parts hold it, but
 * for the line break that ends it, so a command pasted into a terminal waits for Enter. */
export const copiedText = (pre: Node) => textOf(pre).replace(/\n$/, "");

/** How long the button still says it copied once the pointer has left it. */
const SAID = 1600;

/** The button that copies a block. It says it copied until it loses focus, or a moment after
 * the pointer leaves it. */
function CopyButton({ text, code }: { text: string; code: RefObject<HTMLElement | null> }) {
  const [copied, setCopied] = useState(false);
  const [left, setLeft] = useState(false);
  useEffect(() => {
    if (!copied || !left) return;
    const after = setTimeout(() => setCopied(false), SAID);
    return () => clearTimeout(after);
  }, [copied, left]);
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(text);
      setCopied(true);
    } catch {
      // A server with no https gives the page no clipboard: the code is selected, to copy by hand.
      if (code.current) getSelection()?.selectAllChildren(code.current);
    }
  };
  return (
    <button
      type="button"
      className={copied ? "copy done" : "copy"}
      onClick={() => void copy()}
      onBlur={() => setCopied(false)}
      onPointerEnter={() => setLeft(false)}
      onPointerLeave={() => setLeft(true)}
    >
      {copied ? <Check aria-hidden="true" /> : <Copy aria-hidden="true" />}
      {copied ? "Copied" : "Copy"}
    </button>
  );
}

function Block({ text, copied, lang }: { text: string; copied: string; lang: string | undefined }) {
  const code = useRef<HTMLElement>(null);
  return (
    <div className="code">
      <div>
        <span>{lang}</span>
        <CopyButton text={copied} code={code} />
      </div>
      {/* A wide block scrolls; a keyboard reaches it to do so. */}
      <pre tabIndex={0}>
        <code ref={code}>
          {runs(text, lang).map((run, at) =>
            run.kind ? (
              <span key={at} className={`tok-${run.kind}`}>
                {run.text}
              </span>
            ) : (
              run.text
            ),
          )}
        </code>
      </pre>
    </div>
  );
}

/** Draws `source` with what `load` gives, or gives nothing when the library can't load or
 * the diagram can't be drawn, so the page keeps showing it as code. */
export async function drawing<Drawn>(
  load: () => Promise<(id: string, source: string) => Promise<Drawn>>,
  id: string,
  source: string,
): Promise<Drawn | undefined> {
  try {
    const draw = await load();
    return await draw(id, source);
  } catch {
    return undefined;
  }
}

/** The library is a chunk of its own, loaded by the first guide with a diagram. */
const loadMermaid = () => import("./diagram.ts").then((module) => module.draw);

function Diagram({ source, code }: { source: string; code: ReactNode }) {
  const id = `diagram-${useId().replace(/[^A-Za-z0-9_-]/g, "")}`;
  const [drawn, setDrawn] = useState<SVGSVGElement>();
  const into = useRef<HTMLDivElement>(null);
  useEffect(() => {
    let shown = true;
    void drawing(loadMermaid, id, source).then((svg) => {
      if (shown) setDrawn(svg);
    });
    return () => {
      shown = false;
    };
  }, [id, source]);
  useEffect(() => {
    if (drawn) into.current?.replaceChildren(drawn);
  }, [drawn]);
  if (!drawn) return code;
  return (
    <figure className="diagram">
      <div ref={into} />
      <figcaption>Drawn from the guide's Mermaid diagram</figcaption>
    </figure>
  );
}

export function CodeBlock({ node }: { node: Node }) {
  const text = textOf(node);
  const lang = languageOf(node);
  const block = <Block text={text} copied={copiedText(node)} lang={lang} />;
  return lang === "mermaid" ? <Diagram source={text} code={block} /> : block;
}
