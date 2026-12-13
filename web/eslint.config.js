import js from "@eslint/js";
import reactHooks from "eslint-plugin-react-hooks";
import tseslint from "typescript-eslint";

/** The application never renders a string as HTML, or runs one (design/ui.md, "Security"). */
const NEVER_HTML = "Render text as text: the application never renders a string as HTML.";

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
      "no-restricted-properties": [
        "error",
        ...["innerHTML", "outerHTML", "insertAdjacentHTML"].map((property) => ({ property, message: NEVER_HTML })),
        { object: "document", property: "write", message: NEVER_HTML },
      ],
      "no-restricted-syntax": [
        "error",
        { selector: "JSXAttribute[name.name='dangerouslySetInnerHTML']", message: NEVER_HTML },
        { selector: "Property[key.name='dangerouslySetInnerHTML']", message: NEVER_HTML },
        { selector: "JSXAttribute[name.name='srcDoc']", message: NEVER_HTML },
      ],
    },
  },
);
