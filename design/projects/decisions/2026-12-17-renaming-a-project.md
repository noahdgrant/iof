# Projects: renaming a project

| | |
|---|---|
| Status | Proposed |
| Date | 2026-12-17 |
| Author | Noah Grant |
| Design | [projects design](../../projects.md#renaming-a-project) |
| Requirements | IOF-386, IOF-186, IOF-190, IOF-191, IOF-196, IOF-200, IOF-231, IOF-232, IOF-239 |

## Decision

An install admin renames any project, the default one included, with `PUT /v1/projects/{name}/name` `{"name"}`, `iof project rename <from> <to>` or the project's settings page in the web UI. IOF-386 is new. Renaming was a non-goal of the projects design, which this decision changes.

**The install records which project is the default** (IOF-191), by the project and not by its name: `projects.is_default`, set on one project. A fresh install's default project is still created as `default`, and the migration marks the project of that name in an install that has one. A call, key, page, sign-in or check-in that names no project acts in the default project whatever it is called, and new install admin keys belong to it. In the configuration, `[signer]` and an `[[oidc.map]]` entry with no `project` are the default project's whatever its name, while `[projects.<name>.signer]` and an entry's `project` name a project by its name. So the server refuses at start a signer table of the default project's name, which it can see only once the database is open, in place of refusing `[projects.default.signer]` when it reads the file. `GET /v1/projects`, `iof project list` and the Projects page say which project is the default.

**The default project can be renamed, and stays the default.** An install should not be stuck with a project named `default` it does not use. Afterwards a new project may take the name `default`; it is not the default, and the configuration may give it `[projects.default.signer]`. No requirement said the default project is named `default`, so none changes: IOF-191 says an install has a default project. IOF-386 says the default project can be renamed. Changing which project is the default is not built.

**Everything the project holds moves in one transaction.** Every table with a `project` column, and the `projects` row, takes the new name, on SQLite and PostgreSQL. The tables are read from the schema at the rename, so one added later moves too. PostgreSQL's `signers` table is left out: it holds the signers each copy's configuration names, under the configuration's names, and the default project's under `[signer]`, which no project can be named. A row and the rows that hang off it can't move in one statement, so each reference waits for the end of the transaction: SQLite's `defer_foreign_keys`, and on PostgreSQL references made `DEFERRABLE` by a migration and deferred for the rename alone. Keys keep their tokens, people their roles, devices the sets they hold, and the change log its entries.

**The change log records it** as `rename_project` `{"from", "to"}`, in the install's log (IOF-232) and in the project's own, so its people see why the name changed.

**A rename is refused while the server's configuration names the project.** A `[projects.<name>.signer]` table and an `[[oidc.map]]` entry's `project` are read at start and can't follow a rename. Left behind, the renamed project would have no signer and send no sets, and sign-in would take away the roles the provider gave in it. The refusal (409) names the table or says it is an `[[oidc.map]]` entry. The install admin changes the configuration to the new name, restarts the server and renames. Until the rename, the configuration names a project that does not exist yet, which it allows: the old one sends no new sets, and devices keep the ones they hold.

**The default project is not renamed to a name the configuration gives a signer table** (409): it signs with `[signer]`, and the table would give it a second key (IOF-190). The install admin removes the table and restarts first.

**A rename is no event for a plugin granted the project.** Its grant names the new name, in the same transaction as the rest of the rename, at the place the old one had, and nothing else of the plugin changes: it is not stopped or started again, and its waiting events and timers are kept. A waiting event is delivered naming the new name. A plugin call that began before the rename and names the old name in `host.call`, `emit` or its storage acts in the renamed project: the host finds the project at the same place in the grant, since any other change to a grant ends the calls under it, and reads it in the transaction that writes. A request of the plugin's already under way when the rename commits, such as one held by a decision hook, is refused (401) as a person's or a key's would be.

**A plugin's storage is held by project.** Version 0.4.0 of the plugin interface gives each storage function a `project`. A key with one is held by that project, in `plugin_storage.project`, and moves with it as every other row with a `project` column does; a plugin reads or writes it only while it is granted the project, and it counts against `storage_bytes` only then: the keys of a project the plugin is no longer granted are kept, uncounted, for when it is granted the project again. A key with none is the plugin's across the install and is left as it is. Rollout schedules keeps each schedule and schedule template in its project's keys, without the name. A plugin built for 0.3.0 is stopped until a version built for 0.4.0 is installed, and the storage it had becomes install-wide keys: there are no users yet, and no plugin moves it.

**The old name is free afterwards.** Nothing is kept of it. A key or person of the renamed project that still sends the old name in `IoF-Project` is refused (403, naming the project the key belongs to), or answered 404 when no project has it. If a new project later takes the old name, a key or person of the renamed one has no role there and is refused just the same. Only an install admin, who acts in every project, would reach the new project with a stale header, and it is an install admin who reuses the name.

**Nothing else follows the name.** Saved page URLs and scripts that send the old name stop working, with an error that names the project. A webhook delivery queued before the rename carries the old name in its body.

## Alternatives

**Keep the default project's name fixed at `default`.** The first proposal of this decision. Nothing that names no project could change meaning, and no code had to learn which project is the default. The owner did not want an install stuck with a project named `default` it does not use.

**Let an install admin choose another project as the default.** More than renaming needs, and it would move what every script, key and page that names no project acts in. It stays out, as deleting a project does.

**Keep the old name working as an alias.** Saved URLs and scripts would go on working. Every lookup of a project would need to resolve aliases, an alias would block a new project of that name for good, and a stale name could later mean two things. A clear refusal is safer.

**Rename the configuration's entries too.** The server does not write its configuration file, and on PostgreSQL several copies each read their own.

**Allow a rename the configuration still names, and leave it to the install admin.** Simpler. The renamed project would silently stop sending sets, and sign-in would take away the provider's roles in it, until someone noticed.

**Refuse a rename while a plugin is granted the project.** The first proposal of this decision: the install admin takes the grant away, renames and grants it again, which starts the plugin afresh. Rollout schedules is shipped with IoF, so most projects would hit it. It is three steps, and it loses data: a plugin's storage was one set of keys for the install, and a plugin that put the project's name in its keys, as rollout schedules did, no longer saw them after the rename, while a new project given the old name would.

**Keep storage install-wide, and tell the plugin of the rename.** Each plugin would have to move its own keys, and one that did not, or failed part way, would lose them. Storage held by the project moves in the rename's transaction with nothing asked of the plugin.

**Keep the old name working for a call that is running.** A record of renames would be kept, against keeping nothing of the old name. The place in the grant tells the same for the one call, and nothing outlives it.

**Keep the old name taken.** Nothing new could ever answer to it. It would stop the demo project's name, the reason for renaming, being used again.

**Cascade the references with `ON UPDATE CASCADE`.** The same effect on PostgreSQL, but SQLite would need every table made again to change its references, and a rename would still need the order of the tables right.
