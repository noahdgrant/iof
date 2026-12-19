/** A Mermaid diagram of a guide, drawn in the browser at the strict security level and
 * loaded only by a guide that has one (design/ui.md, "Guides"). The library gives the
 * drawing as SVG text, which is parsed as XML and added as elements, never rendered as HTML:
 * with only the SVG elements a drawing is made of, no handler, no link but to http, https or
 * a part of the page, and its styles set through the page's own CSSOM, as the content
 * security policy lets. */
import mermaid from "mermaid";

mermaid.initialize({ startOnLoad: false, securityLevel: "strict" });

const SVG = "http://www.w3.org/2000/svg";
/** The elements a drawing keeps: shapes, text, links, and what they refer to. Any other,
 * such as a script, an animation, a picture or one that holds HTML, is removed. */
const KEPT = new Set([
  "svg",
  "g",
  "path",
  "rect",
  "circle",
  "ellipse",
  "line",
  "polyline",
  "polygon",
  "text",
  "tspan",
  "a",
  "defs",
  "marker",
  "use",
  "title",
  "desc",
  "clipPath",
  "linearGradient",
  "radialGradient",
  "stop",
]);

/** `element` and what is in it with only the elements of `KEPT`, no handler, and no link
 * but a link element's to http, https or a part of the page, or another's to a part of the
 * drawing; each style attribute is taken out and returned with the element it was on. */
function cleaned(element: Element, styles: [Element, string][]) {
  for (const child of [...element.children]) {
    if (child.namespaceURI !== SVG || !KEPT.has(child.localName)) child.remove();
    else cleaned(child, styles);
  }
  for (const attribute of [...element.attributes]) {
    const name = attribute.localName.toLowerCase();
    const kept = element.localName === "a" ? /^(https?:|#)/i : /^#/;
    if (name.startsWith("on") || (name === "href" && !kept.test(attribute.value.trim()))) {
      element.removeAttributeNode(attribute);
    } else if (name === "style") {
      styles.push([element, attribute.value]);
      element.removeAttributeNode(attribute);
    }
  }
}

/** `source` drawn as an SVG element of `document`; it rejects when the diagram can't be
 * drawn. `id` is unique on the page. The drawing is named by the diagram's own `accTitle`
 * and `accDescr`, or as a diagram when it has none. */
export async function draw(id: string, source: string): Promise<SVGSVGElement> {
  const { svg } = await mermaid.render(id, source);
  const parsed = new DOMParser().parseFromString(svg, "image/svg+xml");
  const root = parsed.documentElement;
  if (root.namespaceURI !== SVG || root.localName !== "svg") throw new Error("Mermaid gave no drawing");
  const styles: [Element, string][] = [];
  cleaned(root, styles);
  const drawn = document.importNode(root, true) as unknown as SVGSVGElement;
  // Each style the drawing had, such as its colours as custom properties, set one property
  // at a time, which the policy allows where it refuses a style attribute.
  const imported = new Map<Element, Element>();
  const pair = (from: Element, to: Element) => {
    imported.set(from, to);
    [...from.children].forEach((child, at) => pair(child, to.children[at]!));
  };
  pair(root, drawn);
  for (const [element, style] of styles) {
    const target = imported.get(element) as SVGElement | undefined;
    for (const declaration of style.split(/;(?![^(]*\))/)) {
      const colon = declaration.indexOf(":");
      if (colon < 0) continue;
      target?.style.setProperty(declaration.slice(0, colon).trim(), declaration.slice(colon + 1).trim());
    }
  }
  if (!drawn.hasAttribute("aria-labelledby")) drawn.setAttribute("aria-label", "A diagram");
  return drawn;
}
