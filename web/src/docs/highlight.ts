/** Code in a guide, in the colours of the theme: Prism splits it into tokens, never HTML, and
 * the page shows each as a span of text (design/ui.md, "Guides"). Only the languages the
 * guides use are loaded; any other is shown plain. */
import "./prism-manual.ts";
import Prism from "prismjs";
import "prismjs/components/prism-bash.js";
import "prismjs/components/prism-c.js";
import "prismjs/components/prism-cpp.js";
import "prismjs/components/prism-cmake.js";
import "prismjs/components/prism-csv.js";
import "prismjs/components/prism-go.js";
import "prismjs/components/prism-json.js";
import "prismjs/components/prism-python.js";
import "prismjs/components/prism-rust.js";
import "prismjs/components/prism-toml.js";
import "prismjs/components/prism-yaml.js";

/** What a token is, each with a colour of the theme: a command or keyword, a flag or number,
 * a string, a comment, a function's name and an operator. */
export type Kind = "cmd" | "flag" | "str" | "com" | "fn" | "op";

/** A run of code, with what it is when it is a token the theme colours. */
export type Run = { text: string; kind?: Kind };

/** The language Prism knows by each name a guide's fence uses for it. */
const LANGUAGES: Record<string, string> = {
  sh: "bash",
  bash: "bash",
  shell: "bash",
  console: "bash",
  c: "c",
  h: "c",
  cpp: "cpp",
  "c++": "cpp",
  cmake: "cmake",
  csv: "csv",
  go: "go",
  json: "json",
  python: "python",
  py: "python",
  rust: "rust",
  rs: "rust",
  toml: "toml",
  yaml: "yaml",
  yml: "yaml",
  xml: "markup",
  html: "markup",
};

/** The kind of each type of Prism token, or none for one shown plain, such as a shell's
 * builtin, `set` in `iof flag set`. */
const KINDS: Record<string, Kind | null> = {
  builtin: null,
  function: "cmd",
  keyword: "cmd",
  tag: "cmd",
  property: "cmd",
  key: "cmd",
  parameter: "flag",
  number: "flag",
  boolean: "flag",
  constant: "flag",
  "attr-name": "flag",
  variable: "flag",
  string: "str",
  char: "str",
  "attr-value": "str",
  regex: "str",
  url: "str",
  comment: "com",
  prolog: "com",
  doctype: "com",
  cdata: "com",
  shebang: "com",
  "function-name": "fn",
  "class-name": "fn",
  macro: "fn",
  directive: "fn",
  "assign-left": "fn",
  operator: "op",
  punctuation: "op",
};

/** The language Prism knows `lang` by, if it is loaded for it. */
function languageOf(lang: string | undefined): string | undefined {
  const name = lang?.toLowerCase();
  return name !== undefined && Object.hasOwn(LANGUAGES, name) ? LANGUAGES[name] : undefined;
}

function kindOf(token: Prism.Token): Kind | undefined {
  const aliases = typeof token.alias === "string" ? [token.alias] : (token.alias ?? []);
  for (const type of [token.type, ...aliases]) if (Object.hasOwn(KINDS, type)) return KINDS[type] ?? undefined;
  return undefined;
}

function flatten(stream: Prism.TokenStream, kind: Kind | undefined, runs: Run[]) {
  if (typeof stream === "string") {
    runs.push(kind ? { text: stream, kind } : { text: stream });
    return;
  }
  if (Array.isArray(stream)) {
    for (const each of stream) flatten(each, kind, runs);
    return;
  }
  flatten(stream.content, kindOf(stream) ?? kind, runs);
}

/** In a shell, the first word of a line is the command it runs, which Prism leaves plain
 * unless it knows the program, as it does not know `iof`. */
function commands(runs: Run[]): Run[] {
  const marked: Run[] = [];
  let lineStart = true;
  for (const run of runs) {
    if (run.kind) {
      marked.push(run);
    } else {
      // Each word that starts a line, after any spaces: at the start of the run when a line
      // starts there, and after each line break in it.
      const word = /(^|\n)([ \t]*)([A-Za-z_][\w.-]*)(?=[ \t\n]|$)/g;
      let at = 0;
      for (const found of run.text.matchAll(word)) {
        if (found.index === 0 && found[1] === "" && !lineStart) continue;
        const from = found.index + found[1]!.length + found[2]!.length;
        if (from > at) marked.push({ text: run.text.slice(at, from) });
        marked.push({ text: found[3]!, kind: "cmd" });
        at = from + found[3]!.length;
      }
      if (at < run.text.length) marked.push({ text: run.text.slice(at) });
    }
    lineStart = run.text.endsWith("\n");
  }
  return marked;
}

/** `code` as runs of text, each token of `lang` with its kind; the whole of it as one plain
 * run when the language is not one Prism is loaded for. */
export function runs(code: string, lang: string | undefined): Run[] {
  const name = languageOf(lang);
  const grammar = name === undefined ? undefined : Prism.languages[name];
  if (!grammar) return [{ text: code }];
  const flat: Run[] = [];
  flatten(Prism.tokenize(code, grammar), undefined, flat);
  return name === "bash" ? commands(flat) : flat;
}
