# Labels

What the repository's labels mean. Read by `ns-triage`.

- **`area:`**: where a unit lives. A unit gets the area it changes most.
  - `area:protocol`: the messages, the schema, the test vectors and the connector interface.
  - `area:agent`: the portable C agent core and its Linux test platform.
  - `area:zephyr`: the Zephyr package, including the LwM2M transport.
  - `area:server`: `iof-server`, the `iof` tool and the operator API.
  - `area:connector`: connectors, such as the one for Eclipse Leshan, and their tests.
  - `area:docs`: requirements, designs, the README and these pages.
- **`type:`**: the kind of change, named as the Conventional Commit types are (`type:feat`, `type:fix`, `type:refactor`, `type:docs`, `type:test`, `type:chore` and so on). It becomes the type in the change request's title.
- **`priority:`**: `priority:critical` is fix next, `priority:high` blocks other work or is a security issue, `priority:medium` is normal, `priority:low` can wait.
- **`status:`**: where the unit is. `ns` owns it while a unit runs, so do not set it by hand on a unit in progress. The meanings are `ns`'s own: `status:needs-triage`, `status:needs-info`, `status:needs-repro`, `status:needs-define`, `status:ready-for-agent`, `status:in-progress`, `status:waiting-for-human`, `status:stuck` and `status:wontfix`.
- **`epic`**: a tracking issue whose body is a checklist of units. It has no change request of its own, and carries `status:waiting-for-human` until its units are done so that `ns` does not triage or run it.
- **`spike`**: a unit whose result is a write-up of what was measured or tried, not a feature. Its change request adds the write-up, and may keep the code it ran under `research/spikes/` (see `stack.md`).
- **`blocked`**: waiting on a decision or on hardware. The issue says which. Remove it when the decision is made.
- **`needs-human-merge`**: on a change request `ns` left for a person to merge.
