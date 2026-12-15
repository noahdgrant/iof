/** Whether the server says the install is only for trying IoF, as the try-it image's is: it
 * writes `true` in the page's `iof-not-for-production` meta element, which `index.html`
 * holds (design/ui.md, "Not for production"). */
export function notForProduction(said: string | undefined): boolean {
  return said === "true";
}
