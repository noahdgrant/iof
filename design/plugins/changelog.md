# IoF plugins design: changelog

Newest first. Each entry names the version it changed.

| Date | Version | Change | By |
|---|---|---|---|
| 2026-12-09 | 1.2 | A plugin declares its name and what it needs: the memory and time of one call, in a custom section the server reads before it runs the component, so installing takes no name and no numbers; `--as` installs it under another name. An install admin may override either limit, may set a maximum in the configuration file, and the tools show what a plugin used and which limit stopped it. It replaces IOF-201 with IOF-241. Approved by Noah Grant's decision of 2026-12-09. | Noah Grant |
| 2026-12-09 | 1.1 | Actions: a plugin lists what operators can ask of it, and a route calls one in a project, held to the access the action needs. The interface is 0.2.0. Approved by Noah Grant's decisions of 2026-12-08, for the rollout schedules plugin, which needs them. | Noah Grant |
| 2026-12-08 | 1 | Created and approved by Noah Grant's decisions of 2026-12-08: plugins as sandboxed WebAssembly components, their grants, limits and failure, and their decision hooks. | Noah Grant |
