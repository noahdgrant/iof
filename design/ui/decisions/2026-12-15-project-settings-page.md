# A project settings page, which the requirement of a flag template moves to

| | |
|---|---|
| Status | Accepted |
| Date | 2026-12-15 |
| Author | Noah Grant |
| Design | [web UI design](../../ui.md), [flag templates design](../../templates.md), [projects design](../../projects.md) |
| Requirements | IOF-190, IOF-360, IOF-362 |

## Decision

The web UI has a page of the project's own settings, `/project-settings`, the last page under Govern in the rail. It holds what a project's admins set about the project as a whole, and what IoF knows of the project that they should see. A setting of the project added later goes on it, as a section of its own.

It shows the project's name, when it was created and its signer: a key file's key ID, a signing service, or none. It reads them from a new route, `GET /v1/project`, which any role may call. The signer is set in the server's configuration and the page only shows it, so the page says so. The route gives the key ID and whether the signer is a file or a service, never the key, its path or the service's address.

The requirement that every new flag comes from a template moves to this page from `/flag-templates`. The templates page still says whether the project requires one, links here to change it, and keeps refusing to delete the last template while it is on.

The rail shows the page to the project's admins, and to anyone with `flag-templates.manage` limited neither to groups nor to owned flags, who may set the requirement. Anyone with a role who opens it reads it, as they may read each of its parts through the API.

The [templates in the web UI decision](../../templates/decisions/2026-12-15-templates-in-the-web-ui.md), still Proposed, no longer puts the requirement on the templates page.

## Context

The templates decision put the requirement on the templates page because IoF had no page of a project's own settings. As a project gains settings, its admins need one place to find and change them, and to see what the server's configuration gives the project, such as its signing key's ID, which a firmware developer needs to build the matching key into a device.

## Alternatives

**Keep the requirement on the templates page.** Each later setting would then go on whichever page is nearest, and a project's admins would have no one place to look.

**Show the signer only in `/api/session`.** The session is read on every page and is about the person; the signer is about the project and is wanted on one page.

**Give the signing service's URL.** It names a host inside the operator's network, which any role could then read. Its kind is enough to know where the key is.

**A settings page for each person and the project together, behind the menu at the foot of the rail.** That menu holds what a person sets for themselves in the browser; the project's settings are shared and checked by the API.
