import { QueryCache, QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { RouterProvider } from "@tanstack/react-router";
import { setNonce } from "get-nonce";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";

import { ApiError } from "./api/client.ts";
import { refreshInterval } from "./lib/polling.ts";
import { router } from "./router.tsx";
import { NotForProduction } from "./shell/NotForProduction.tsx";
import { signInPage } from "./signin/back.ts";
import "./styles.css";
import { startTheme } from "./theme.ts";

// The content security policy lets a component add a style element only with this page's nonce.
const nonce = document.querySelector<HTMLMetaElement>('meta[name="csp-nonce"]')?.content;
if (nonce) setNonce(nonce);
startTheme();

// Several calls can be answered 401 at once, and leaving a second time would drop the
// sign-in page under way. A page the browser brings back may leave again.
let leaving = false;
window.addEventListener("pageshow", () => {
  leaving = false;
});

const queries: QueryClient = new QueryClient({
  queryCache: new QueryCache({
    onError(error) {
      const { pathname, search } = window.location;
      // A call answered 401 sends the person to sign in, and back to where they were. The
      // guides and the release notes are read signed out (IOF-396), so they send no one.
      const openToAnyone = pathname === "/docs" || pathname.startsWith("/docs/") || pathname === "/release-notes";
      if (error instanceof ApiError && error.status === 401 && pathname !== "/sign-in" && !openToAnyone && !leaving) {
        leaving = true;
        window.location.assign(signInPage(pathname + search));
      }
    },
  }),
  // The API's answer is final: a refusal asked again is refused again.
  defaultOptions: { queries: { retry: false, refetchInterval: () => refreshInterval(queries) } },
});

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <QueryClientProvider client={queries}>
      <NotForProduction />
      <RouterProvider router={router} />
    </QueryClientProvider>
  </StrictMode>,
);
