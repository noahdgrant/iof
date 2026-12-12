# Lists: keyset pages, and what each can be asked

| | |
|---|---|
| Status | Accepted |
| Date | 2026-12-12 |
| Author | Noah Grant |
| Design | [server design](../../server.md#lists) |
| Requirements | IOF-318 |

## Decision

The database finds which items a page holds, and the route then reads those items as it reads the whole list. A cursor holds the last item's sort value and ID. A device's health is `reverted` when it reports a reverted flag, `refused` when it refused its latest flag set, and `ok` when neither. `q` ignores the case of ASCII letters only. A parameter a list does not take is refused. The parameters and the columns each list sorts by are in the [design](../../server.md#lists).

## Context

The [web UI](../../ui.md#what-the-api-gains) design asks for `limit`, `cursor`, `q`, `sort` and filters, and leaves open what they mean.

## Alternatives

**A cursor that counts the items to skip.** Simpler. It lost because an item added or removed between two pages moves another onto both or neither.

**Page in the server's memory after reading the whole list.** One way to compare for every column, versions included. It lost because each page of a large fleet or a long change log would read all of it.

**Sort devices by firmware version.** It lost for now because version order is written differently for SQLite and PostgreSQL. The `firmware` filter picks out one version.

**A health of "pending a change".** It lost because it takes resolving every flag of every device to answer one page.

**Ignore an unknown parameter.** It lost because a misspelt filter would answer with the whole list.
