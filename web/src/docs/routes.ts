/** The guides and the release notes, which anyone may read, signed in or not (IOF-396). Their
 * pages are in a frame of their own, beside the shell's, so a person who is not signed in is
 * not sent to sign in. */
import { createRoute } from "@tanstack/react-router";

import { root } from "../shell/route.tsx";
import { OpenShell } from "../shell/Shell.tsx";
import { DocsPage, GuidePage, PluginGuidePage } from "./DocsPage.tsx";
import { ReleaseNotesPage } from "./ReleaseNotesPage.tsx";

const frame = createRoute({ getParentRoute: () => root, id: "open", component: OpenShell });
const docs = createRoute({ getParentRoute: () => frame, path: "docs", component: DocsPage });
const guide = createRoute({ getParentRoute: () => frame, path: "docs/$name", component: GuidePage });
const pluginGuide = createRoute({ getParentRoute: () => frame, path: "docs/plugins/$plugin", component: PluginGuidePage });

const releaseNotes = createRoute({ getParentRoute: () => frame, path: "release-notes", component: ReleaseNotesPage });
const release = createRoute({ getParentRoute: () => frame, path: "release-notes/$version", component: ReleaseNotesPage });

export const docsPages = frame.addChildren([docs, guide, pluginGuide, releaseNotes, release]);
