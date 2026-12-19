/** Calls to the operator API as the person signed in, under `/api` (design/ui.md, "How
 * it calls the API"). The types are generated from the server's openapi.json. */
import createClient from "openapi-fetch";

import type { paths } from "./schema";

export class ApiError extends Error {
  constructor(
    readonly status: number,
    message: string,
    /** Whether the server has sign-in, which a 401 of the session says. */
    readonly signIn = true,
  ) {
    super(message);
  }
}

/** The error an answer that is not a success stands for, from the API's `{"error": ...}`. */
export function refusal(status: number, body: unknown): ApiError {
  const said = (typeof body === "object" && body !== null ? body : {}) as { error?: unknown; sign_in?: unknown };
  // The server's edge refuses a body over max_body_bytes before the API reads it, in no JSON.
  const unsaid = status === 413 ? "this is larger than the server takes in one request" : "the server refused the request";
  const message = typeof said.error === "string" ? said.error : unsaid;
  return new ApiError(status, message, said.sign_in !== false);
}

/** The operator API in `project`, or in the default one. */
export function operator(project: string | undefined) {
  const client = createClient<paths>({ baseUrl: "/api" });
  client.use({
    async onRequest({ request }) {
      if (project === undefined) return request;
      const url = new URL(request.url);
      url.searchParams.set("project", project);
      const { method, headers, signal } = request;
      // The body is read first: one handed on as a stream is sent over HTTP/2 only.
      const body = await request.arrayBuffer();
      return new Request(url, { method, headers, signal, body: body.byteLength > 0 ? body : undefined });
    },
  });
  return client;
}

/** What a call answers, or the refusal it was given. */
export async function answered<T>(call: Promise<{ data?: T; error?: unknown; response: Response }>): Promise<T> {
  const { data, error, response } = await call;
  if (data === undefined) throw refusal(response.status, error);
  return data;
}

/** What a person or a key may do in a project (design/roles.md). */
export type Level = "viewer" | "member" | "project_admin";

/** Who is signed in, as they stand in one project. */
export interface Session {
  name: string;
  project: string;
  projects: string[];
  /** The default project's name now: a page whose URL names no project is of it. */
  default_project: string;
  /** Their level in the project: a system admin's is project admin. */
  level: Level | null;
  /** What the level grants, which a page checks before it offers a change. */
  permissions: string[];
  /** Whether they are a system admin, a project admin in every project who also manages the
   * projects, the plugins and the install. */
  system_admin: boolean;
  schedules: boolean;
  /** How often a visible page reads what it shows again. */
  refresh_seconds: number;
  webhooks: boolean;
  csrf: string;
}

export async function readSession(project: string | undefined): Promise<Session> {
  const query = project === undefined ? "" : `?project=${encodeURIComponent(project)}`;
  const response = await fetch(`/api/session${query}`);
  const body: unknown = await response.json().catch(() => null);
  if (!response.ok) throw refusal(response.status, body);
  return body as Session;
}
