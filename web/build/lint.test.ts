import { ESLint } from "eslint";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

const eslint = new ESLint({ cwd: fileURLToPath(new URL("..", import.meta.url)) });

async function refused(code: string): Promise<boolean> {
  const [result] = await eslint.lintText(code, { filePath: "src/probe.tsx" });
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
  ])("%s", async (code) => {
    expect(await refused(code)).toBe(true);
  });

  it("allows text", async () => {
    expect(await refused("export const a = <div>{'<b>x</b>'}</div>;")).toBe(false);
  });
});
