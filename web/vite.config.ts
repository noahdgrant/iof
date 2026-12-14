import { fileURLToPath } from "node:url";

import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

import { licences } from "./build/licences.ts";

export default defineConfig({
  // Tailwind's preflight is copied into the stylesheet and is no module of the bundle.
  plugins: [react(), tailwindcss(), licences({ alsoBundled: ["tailwindcss", "@fontsource/ibm-plex-sans", "@fontsource/ibm-plex-mono"] })],
  build: {
    // iof-server's build script embeds what is here (server/iof-server/build.rs).
    outDir: fileURLToPath(new URL("../server/iof-server/web-dist/app", import.meta.url)),
    emptyOutDir: true,
    // The content security policy allows no data: URL, so every asset is a file.
    assetsInlineLimit: 0,
  },
});
