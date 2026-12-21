import { readdirSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

import type { Plugin } from "vite";

/** The licences a bundled package may have, as server/deny.toml does for the server's (IOF-55). */
const ALLOWED = ["0BSD", "Apache-2.0", "BSD-2-Clause", "BSD-3-Clause", "ISC", "MIT"];

/** A font may also be under the SIL Open Font License, which lets it be bundled with
 * software under another licence. It is allowed for the font packages only. */
const allowed = (name: string, license: string) => ALLOWED.includes(license) || (license === "OFL-1.1" && name.startsWith("@fontsource/"));

const MODULES = fileURLToPath(new URL("../node_modules", import.meta.url));

/** The directory of the package a bundled module is from, or nothing for the application's own. */
export function packageDirectory(module: string): string | undefined {
  const found = /^(.*\/node_modules\/(?:@[^/]+\/)?[^/]+)\//.exec(module);
  return found?.[1];
}

/** The notice of one package: its name, version, licence and the licence's own text. */
export function notice(directory: string): string {
  const manifest = JSON.parse(readFileSync(join(directory, "package.json"), "utf8")) as {
    name: string;
    version: string;
    license?: string;
  };
  const { name, version, license } = manifest;
  if (license === undefined || !allowed(name, license)) {
    throw new Error(`${name} ${version} is licensed "${license ?? "not at all"}", which is not allowed`);
  }
  const texts = readdirSync(directory)
    // A package that bundles others' code, as Mermaid's do, ships their notices beside its own.
    .filter((file) => /^(licen[cs]e|notice|copying|third[-_]party[-_]notices)/i.test(file))
    .sort()
    .map((file) => readFileSync(join(directory, file), "utf8").trim());
  const text = texts.length > 0 ? texts.join("\n\n") : STANDARD_TEXTS[license]?.(name);
  if (text === undefined) {
    throw new Error(`${name} ${version} ships no licence file, and there is no text for ${license}`);
  }
  return `${name} ${version} (${license})\n\n${text}\n`;
}

/** The text for a package that names its licence and ships no copy of it. */
const STANDARD_TEXTS: Record<string, (name: string) => string> = {
  MIT: (name) => `Copyright (c) the authors of ${name}

Permission is hereby granted, free of charge, to any person obtaining a copy of this software
and associated documentation files (the "Software"), to deal in the Software without
restriction, including without limitation the rights to use, copy, modify, merge, publish,
distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the
Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or
substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING
BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND
NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM,
DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.`,
};

/** Writes the licence notices of every package bundled, which ship with the application. */
export function licences({ alsoBundled }: { alsoBundled: string[] }): Plugin {
  return {
    name: "iof-licences",
    apply: "build",
    generateBundle(_options, bundle) {
      const directories = new Set(alsoBundled.map((name) => join(MODULES, name)));
      for (const output of Object.values(bundle)) {
        if (output.type !== "chunk") continue;
        for (const module of output.moduleIds) {
          const directory = packageDirectory(module);
          if (directory !== undefined) directories.add(dirname(join(directory, "package.json")));
        }
      }
      this.emitFile({
        type: "asset",
        fileName: "THIRD-PARTY-LICENSES.txt",
        source: [...directories]
          .sort()
          .map(notice)
          .join(`\n${"-".repeat(72)}\n\n`),
      });
    },
  };
}
