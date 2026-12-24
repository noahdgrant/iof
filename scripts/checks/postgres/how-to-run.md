# The PostgreSQL part

Run it alone: `scripts/check.sh postgres`. [What holds for every part](../../../docs/agents/how-to-run.md#run-the-check-parts). It runs the tests of the [server-tests part](../server-tests/how-to-run.md), so after that part it compiles nothing again, and `IOF_CHECK_SHARD` splits them the same way.

## Needs

- Rust, through rustup, and a C compiler.
- Docker, running, which the part starts PostgreSQL in. Without Docker the part passes and checks nothing.
- The network, for crates and the PostgreSQL image.

To use a PostgreSQL you run instead of Docker, set `IOF_TEST_POSTGRES` to its connection URL with no database name, such as `postgres://postgres:password@127.0.0.1:5432`, for a user that may create databases. Each test makes a database of its own and leaves it there.
