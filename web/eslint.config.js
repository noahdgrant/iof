import js from "@eslint/js";
import reactHooks from "eslint-plugin-react-hooks";
import tseslint from "typescript-eslint";

/** The application never renders a string as HTML, or runs one (design/ui.md, "Security"). */
const NEVER_HTML = "Render text as text: the application never renders a string as HTML.";

/** The properties that render or write a string as HTML. */
const HTML_PROPERTIES = [
  ...["innerHTML", "outerHTML", "insertAdjacentHTML"].map((property) => ({ property, message: NEVER_HTML })),
  { object: "document", property: "write", message: NEVER_HTML },
];

export default tseslint.config(
  { ignores: ["node_modules/", "src/api/schema.d.ts"] },
  js.configs.recommended,
  ...tseslint.configs.recommended,
  reactHooks.configs.flat.recommended,
  {
    rules: {
      "no-eval": "error",
      "no-new-func": "error",
      "no-implied-eval": "error",
      "no-script-url": "error",
      "no-restricted-properties": ["error", ...HTML_PROPERTIES],
      // Prism gives a guide's code as tokens, shown as text, in one module; its other
      // functions give it as HTML.
      "no-restricted-imports": [
        "error",
        { patterns: [{ group: ["prismjs", "prismjs/*"], message: `Use docs/highlight.ts. ${NEVER_HTML}` }] },
      ],
      "no-restricted-syntax": [
        "error",
        { selector: "JSXAttribute[name.name='dangerouslySetInnerHTML']", message: NEVER_HTML },
        { selector: "Property[key.name='dangerouslySetInnerHTML']", message: NEVER_HTML },
        { selector: "JSXAttribute[name.name='srcDoc']", message: NEVER_HTML },
      ],
    },
  },
  {
    // The one module that uses Prism, and only its tokens.
    files: ["src/docs/highlight.ts"],
    rules: {
      "no-restricted-imports": "off",
      "no-restricted-properties": [
        "error",
        ...HTML_PROPERTIES,
        ...["highlight", "highlightElement", "highlightAll", "highlightAllUnder"].map((property) => ({
          object: "Prism",
          property,
          message: NEVER_HTML,
        })),
      ],
    },
  },
);
