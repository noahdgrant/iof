/** Tells Prism, before it loads, to colour nothing in the page by itself: the guides take its
 * tokens and show them as text (highlight.ts). */
(globalThis as { Prism?: { manual: boolean } }).Prism = { manual: true };
