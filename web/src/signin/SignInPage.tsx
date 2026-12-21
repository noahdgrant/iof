/** The sign-in page (IOF-163). The sign-in itself is the server's. */
import { useQuery } from "@tanstack/react-query";
import { Navigate, useSearch } from "@tanstack/react-router";

import logoDark from "../../../docs/assets/logo-dark.svg";
import logoLight from "../../../docs/assets/logo-light.svg";
import { ApiError, readSession } from "../api/client.ts";
import { PageHeading } from "../components/page-heading.tsx";
import { Button } from "../components/ui/button.tsx";
import { returnable } from "./back.ts";
import { failure } from "./failures.ts";

export function SignInPage() {
  const search = useSearch({ strict: false }) as { back?: string; failed?: string };
  const back = returnable(search.back) ?? "/flags";
  const failed = failure(search.failed);
  const session = useQuery({ queryKey: ["signed-in"], queryFn: () => readSession(undefined) });
  const off = session.error instanceof ApiError && !session.error.signIn;
  const signedOut = session.error instanceof ApiError && session.error.status === 401;

  if (session.data) return <Navigate to="/flags" replace />;
  return (
    <main className="mx-auto mt-16 flex max-w-sm flex-col items-start gap-4 rounded-lg border border-line bg-surface p-6">
      <img src={logoLight} alt="IoF" width={88} height={40} className="dark:hidden" />
      <img src={logoDark} alt="IoF" width={88} height={40} className="hidden dark:block" />
      <PageHeading title="Sign in" />
      {session.isPending && <p>Loading…</p>}
      {off && (
        <p>
          Sign-in to the web UI is off on this server: its configuration has no <code>[oidc]</code> table. Operator keys still work with the API and{" "}
          <code>iof</code>.
        </p>
      )}
      {signedOut && !off && failed && <p role="alert">{failed}</p>}
      {signedOut && !off && (
        <Button asChild variant="primary">
          <a href={`/sign-in/start?${new URLSearchParams({ next: back })}`}>Sign in</a>
        </Button>
      )}
      {session.isError && !signedOut && <p role="alert">{session.error.message}</p>}
    </main>
  );
}
