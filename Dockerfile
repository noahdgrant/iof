# The IoF server image: iof-server, a static binary, on a minimal base, as a user who is not root.
#
#   docker build -t iof-server .
#   docker run --stop-timeout 60 -v /etc/iof:/etc/iof:ro -v iof-data:/var/lib/iof -p 8443:8443 iof-server
#
# The image sets no configuration. The operator writes /etc/iof/iof.toml and the signing
# key with `iof-server configure` (docs/install.md, "Run it in a container"), and mounts
# them with the certificate files the configuration names. The database belongs in
# /var/lib/iof, a volume: `--database /var/lib/iof/iof.db`.
# `docker stop` kills it after the stop timeout, which has to be longer than the server may
# take to finish its requests (docs/install.md, "Stop the server").
# The server runs as user 65532 and refuses a key or credential file others can read, so
# such a file is owned by 65532 with mode 0600, or the container runs with --user set to
# the files' owner. The other commands run the same way:
#   docker run ... iof-server configure /etc/iof/iof.toml --listen ... --key-id 1
#   docker run ... iof-server init /etc/iof/iof.toml alice
#
# The stage `quickstart` is what docs/quickstart.md runs, and the stage `demo` the demo
# image, iof-demo, which docs/demo.md runs: both for trying IoF only.
#
# The stage `binaries` holds the static iof-server and iof for this platform, which
# scripts/release-build.sh packs for a release.

# The web application (web/), which iof-server embeds. Node.js, the version web/.node-version
# pins, builds it and is in no image that runs.
FROM node:26.15.0-alpine@sha256:86e5f875d14818ce8131f24a3e8936c20694140045b8f03b645e60534852424e AS web
WORKDIR /src/web
COPY web/package.json web/package-lock.json ./
# No package's install script runs.
RUN npm ci --ignore-scripts --no-fund --no-audit
# Its types are generated from the API's document, and it shows the logo and favicon.
COPY docs/assets/logo-light.svg docs/assets/logo-dark.svg docs/assets/favicon.ico /src/docs/assets/
COPY server/iof-server/openapi.json /src/server/iof-server/openapi.json
COPY web/ ./
RUN npm run build

# Rust 1.95.0, the version server/rust-toolchain.toml pins, on Alpine, so the build links
# against musl and the binaries are static.
FROM rust:1.95.0-alpine3.22@sha256:064dfc925d68d1a63f4fd2871bd7dc6e6ea56692989a487185855d62885d90aa AS sources
WORKDIR /src/server
COPY server/ ./
# The guides iof-server and iof build in, which server/iof-guides/docs links to, and the
# release notes, which server/iof-guides/CHANGELOG.md links to.
COPY docs/*.md /src/docs/
COPY CHANGELOG.md /src/CHANGELOG.md

# The rollout schedules plugin, which the quickstart runs and the demo image installs, built
# as scripts/release-plugins.sh builds it for the target server/rust-toolchain.toml names.
FROM sources AS plugins
# The target cache outlives a build and is shared by every checkout on the machine. Cargo
# rebuilds a crate only for a source newer than its artifact, and COPY keeps a file's time,
# so the sources are touched, with the cache locked against a build of other sources.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/server/plugins/target,sharing=locked \
    find . /src/docs /src/CHANGELOG.md -path ./target -prune -o -path ./plugins/target -prune -o -type f \
      -exec touch {} + \
    && (cd plugins && cargo build --release --locked --target wasm32-wasip2 \
      -p iof-plugin-rollout-schedules) \
    && mkdir -p /out/plugins \
    && cp plugins/target/wasm32-wasip2/release/iof_plugin_rollout_schedules.wasm \
      /out/plugins/iof-plugin-rollout-schedules.wasm

# The programs without the web application, for the quickstart, which signs no one in.
FROM sources AS without-web
# How far to optimise, for a build that is only checked and need not be fast: given, cargo
# reads it in place of the release profile's. No release sets it.
ARG CARGO_PROFILE_RELEASE_OPT_LEVEL
# Touched and locked as above.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/server/target,sharing=locked \
    find . /src/docs -path ./target -prune -o -type f -exec touch {} + \
    && cargo build --release --locked --bin iof-server --bin iof \
    && mkdir -p /out/bin \
    && cp target/release/iof-server target/release/iof /out/bin/

# The programs as they are released: with the web application, without which the build fails.
FROM sources AS build
# As above.
ARG CARGO_PROFILE_RELEASE_OPT_LEVEL
COPY --from=web /src/server/iof-server/web-dist/app ./iof-server/web-dist/app
# Touched and locked as above.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/server/target,sharing=locked \
    find . /src/docs /src/CHANGELOG.md -path ./target -prune -o -type f -exec touch {} + \
    && IOF_REQUIRE_UI=1 cargo build --release --locked --bin iof-server --bin iof \
    && mkdir -p /out/bin /out/data \
    && cp target/release/iof-server target/release/iof /out/bin/

FROM scratch AS binaries
COPY --from=build /out/bin/ /

# What the quickstart and the demo image share (samples/quickstart/simulated.sh): what
# builds the Linux sample, which runs as each simulated device, the sample built, and the
# serial connector between it and the server. For trying IoF only.
FROM debian:12-slim@sha256:e67eeead736ff7bbe258ef088bff683635c561b1fcfefad0806c1df4ab49ce0e AS simulated
COPY --chmod=755 scripts/apt-install.sh /usr/local/bin/
RUN apt-install.sh \
      ca-certificates cmake gcc libc6-dev libssl-dev make openssl python3 \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system iof
WORKDIR /src
COPY agent/download.cmake agent/zcbor.cmake agent/
COPY agent/core/ agent/core/
COPY agent/ports/posix/ agent/ports/posix/
COPY connectors/tcp/ connectors/tcp/
COPY connectors/serial/ connectors/serial/
COPY samples/linux/serial/ samples/linux/serial/
# Built here so that a start only compiles the new public key in.
RUN cmake -S samples/linux/serial -B /opt/sample && cmake --build /opt/sample \
    && chown -R iof /opt/sample samples/linux/serial/src
COPY samples/quickstart/simulated.sh /usr/local/lib/iof/
COPY --chmod=755 samples/quickstart/iof /usr/local/bin/

# The quickstart (docs/quickstart.md), which samples/quickstart/compose.yaml builds: both
# programs from the stage without the web application, the rollout schedules plugin, and
# three simulated devices.
FROM simulated AS quickstart
COPY --from=without-web /out/bin/iof-server /usr/local/bin/iof-server
COPY --from=without-web /out/bin/iof /usr/local/libexec/iof
COPY --from=plugins /out/plugins/iof-plugin-rollout-schedules.wasm /usr/local/lib/iof/
COPY --chmod=755 samples/quickstart/start.sh /usr/local/bin/
USER iof
CMD ["start.sh"]

# Dex, the OIDC provider of the demo image: a static binary, and its pages.
FROM ghcr.io/dexidp/dex:v2.44.0@sha256:5d0656fce7d453c0e3b2706abf40c0d0ce5b371fb0b73b3cf714d05f35fa5f86 AS dex

# The demo image, iof-demo (docs/demo.md, samples/demo): both programs as they are
# released, with the web UI, Dex to sign in with, the rollout schedules plugin, people with each
# role, teams, sample flags, a device field and a flag field, and simulated devices.
# NOT FOR PRODUCTION: it serves plain HTTP, its server says so in its log and on every page,
# and each start makes its keys and secrets anew.
#   docker run --rm -p 127.0.0.1:8080:8080 -p 127.0.0.1:5556:5556 iof-demo
FROM simulated AS demo
COPY --from=build /out/bin/iof-server /usr/local/bin/iof-server
COPY --from=build /out/bin/iof /usr/local/libexec/iof
COPY --from=dex /usr/local/bin/dex /usr/local/bin/dex
COPY --from=dex /srv/dex/web /srv/dex/web
COPY --from=plugins /out/plugins/iof-plugin-rollout-schedules.wasm /usr/local/lib/iof/
# The simulated devices' own program, built here so that a start only compiles the new public
# key in, as the Linux sample is above.
COPY samples/linux/demo/ samples/linux/demo/
RUN cmake -S samples/linux/demo -B /opt/demo-device \
    && cmake --build /opt/demo-device --parallel \
    && chown -R iof /opt/demo-device
COPY samples/demo/dex.yaml samples/demo/devices.txt samples/demo/people.txt /etc/iof-demo/
COPY --chmod=755 samples/demo/start.sh samples/demo/sign-in.py /usr/local/bin/
USER iof
EXPOSE 8080 5556
HEALTHCHECK --interval=2s --start-period=5m CMD ["test", "-f", "/tmp/iof/ready"]
CMD ["start.sh"]

# The server image, the last stage, so a build that names no target makes it.
#
# Distroless static, non-root variant: CA certificates for the signing service's HTTPS, and
# user 65532, no shell.
FROM gcr.io/distroless/static-debian12:nonroot@sha256:afa5c872c891853ca7fcf1f12c3edb23f7eeef36189728842dd51042ff57f7ab
COPY --from=build /out/bin/iof-server /usr/local/bin/iof-server
COPY --from=build --chown=65532:65532 /out/data /var/lib/iof
USER 65532:65532
VOLUME /var/lib/iof
ENTRYPOINT ["/usr/local/bin/iof-server"]
CMD ["serve", "/etc/iof/iof.toml"]
