import { ESLint } from "eslint";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

const eslint = new ESLint({ cwd: fileURLToPath(new URL("..", import.meta.url)) });

async function refused(code: string, filePath = "src/probe.tsx"): Promise<boolean> {
  const [result] = await eslint.lintText(code, { filePath });
  return result!.messages.some((message) => message.severity === 2);
}

describe("the lint refuses a string rendered as HTML", () => {
  it.each([
    "export const a = <div dangerouslySetInnerHTML={{ __html: '<b>x</b>' }} />;",
    "export const a = { dangerouslySetInnerHTML: { __html: 'x' } };",
    "export const a = <iframe srcDoc='<p>x</p>' title='x' />;",
    "export function a(e: HTMLElement) { e.innerHTML = 'x'; }",
    "export function a(e: HTMLElement) { e.insertAdjacentHTML('beforeend', 'x'); }",
    "export const a = () => eval('1');",
    "import Prism from 'prismjs'; export const a = Prism.highlight('x', Prism.languages.bash!, 'bash');",
    "import P from 'prismjs'; export const a = P.highlight('x', P.languages.bash!, 'bash');",
    "import 'prismjs/components/prism-bash.js';",
  ])("%s", async (code) => {
    expect(await refused(code)).toBe(true);
  });

  it("refuses Prism's HTML in the one module that uses Prism", async () => {
    const highlight = "src/docs/highlight.ts";
    expect(await refused("import Prism from 'prismjs'; export const a = () => Prism.highlightAll();", highlight)).toBe(true);
    expect(await refused("export function a(e: HTMLElement) { e.innerHTML = 'x'; }", highlight)).toBe(true);
    expect(await refused("import Prism from 'prismjs'; export const a = Prism.tokenize('x', Prism.languages.bash!);", highlight)).toBe(false);
  });

  it("allows text", async () => {
    expect(await refused("export const a = <div>{'<b>x</b>'}</div>;")).toBe(false);
  });
});
