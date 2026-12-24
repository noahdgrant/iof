# The fuzz part

Run it alone: `scripts/fuzz.sh <envelope|payload> <seconds>`. [What holds for every part](../../../docs/agents/how-to-run.md#run-the-check-parts).

## Needs

- `clang` with libFuzzer and the sanitizers (`clang-18` and `libclang-rt-18-dev` in CI). `CC` names the one to use.
- CMake, `make` and OpenSSL 3's headers (`libssl-dev` on Debian and Ubuntu).
- `git` and `python3`.
- The network on the first build, for zcbor.

It has no `run` script, so `scripts/check.sh` neither lists nor runs it, and `IOF_CHECK_SKIP` refuses its name. `.github/workflows/check-fuzz.yml` runs it.
