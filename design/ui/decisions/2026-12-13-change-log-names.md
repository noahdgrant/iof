# Change log: an entry holds the name of what it changed

| | |
|---|---|
| Status | Accepted |
| Date | 2026-12-13 |
| Author | Noah Grant |
| Design | [web UI design](../../ui.md), [roles design](../../roles.md) |
| Requirements | IOF-42, IOF-59, IOF-318 |

## Decision

The detail of an entry that gives a key, person, team or owner by its ID also gives its `name`, as it was when the change was made: `revoke_key`, `set_key_access`, `set_person_access`, `set_install_admin`, `add_owner`, `remove_owner` and `set_team_members`.

The application holds words for every action, typed from the `action` values of the API's document, so an action added there without words does not compile. The document names every action either log holds, and a test holds it to the server's source.

## Context

The change log reads in words: "revoked the key ci-script". These entries held only an ID, and "revoked the key 3" says nothing to a person.

## Alternatives

**Looking the names up in the application.** It would read every key and person to show one page of the log, which IOF-318 rules out, and only an admin may read them. A deleted team has no name left to find, and a person's name can change after the entry was made.

**Looking them up as the server answers the log.** It has the same trouble with a deleted team and a changed name.

**The server writing the sentence.** The API would then hold wording for one reader, in one language.
