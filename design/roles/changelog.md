# IoF roles design: changelog

Newest first. Each entry names the version it changed.

| Date | Version | Change | By |
|---|---|---|---|
| 2026-12-08 | 1.6 | Plugins hold a role and limits in the projects they are granted, own flags, and are managed by install admins. Approved by Noah Grant's decisions of 2026-12-08. Version 1.5 is superseded. | Noah Grant |
| 2026-12-08 | 1.5 | Custom fields: `flags.create` also sets a flag's values, `groups.manage` also sets a device's values and a group's match, definitions are for the `admin` role, and the new routes. Approved by Noah Grant's decisions of 2026-12-08. Version 1.4 is superseded. | Noah Grant |
| 2026-12-08 | 1.4 | The decision hook routes need the admin role itself, not limited to groups. Approved by Noah Grant's decisions of 2026-12-08. Version 1.3 is superseded. | Noah Grant |
| 2026-12-08 | 1.3 | The webhook routes, for a project's admins not limited to groups. Approved by Noah Grant's decisions of 2026-12-08. Version 1.2 is superseded. | Noah Grant |
| 2026-12-08 | 1.2 | Roles and limits are held per project; install admins; `settings.manage` is gone. Approved by Noah Grant's decisions of 2026-12-08. Version 1.1 is superseded. | Noah Grant |
| 2026-12-07 | 1.1 | A role is a set of permissions, with custom roles; a limit to owned flags; flag owners and teams. Approved by Noah Grant's decisions of 2026-12-07. Version 1 is superseded. | Noah Grant |
| 2026-12-05 | 1 | Approved by Noah Grant, from the 2026-12-04 interview. | Noah Grant |
| 2026-12-05 | 1 | Created: roles and group scope for API keys and people, how each operator API route is checked, and how OIDC sign-in stores people. | Noah Grant |
