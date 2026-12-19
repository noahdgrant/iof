# Server: a try-it image, with Dex on loopback and a server marked not for production

| | |
|---|---|
| Status | Superseded by [the demo image](2026-12-19-demo-image.md) |
| Date | 2026-12-15 |
| Author | Noah Grant |
| Design | [server design](../../server.md#configuration), [web UI design](../../ui.md#not-for-production) |
| Requirements | IOF-163, IOF-166 |

## Context

Seeing IoF's web UI took a configuration file, a TLS certificate, a signing key and an OIDC identity provider. The server image holds `iof-server` alone, and the quickstart publishes no port and shows no web UI. A second published image, `iof-try`, is only for trying IoF: one `docker run` gives the web UI, sample flags and simulated devices ([guide](../../../docs/try-it.md)). The production image does not change.

## Decision

- **Dex is the identity provider**, in the image, configured by a file in it, with one fixed user whose email and password the guide gives. The web UI signs in only through OIDC, and the server gets no password sign-in.
- **Plain HTTP on localhost.** The guide publishes the ports on loopback alone, and the server runs with `insecure_http`. The server accepts an `http://` OIDC issuer only when `insecure_http` is set and the issuer's host is a loopback address or `localhost`. Every other issuer still needs https.
- **Dex has a port of its own**, published beside the web UI's. The browser and the server both reach Dex at the issuer, `http://localhost:<port>/dex`, so the container listens on the port it publishes. `IOF_TRY_PORT` and `IOF_TRY_DEX_PORT` change both where 8080 or 5556 is taken.
- **Not for production, said three ways:** the image's own name, a line in the log at start from both the image and the server, and a banner on every page of the web UI. The server's line and the banner come from `not_for_production`, a key of the configuration, off by default. The server writes it into each page it serves, so the banner shows before anyone signs in.
- **Nothing is kept.** The signing key, the operator key and Dex's client secret are made at each start, Dex keeps its own keys in memory, and the database is in the container.
- **The fixed user is an install admin.** IoF knows a person only once they have signed in, and Dex's password users carry no groups for a map to read, so the image signs the user in once itself at start, as a browser does, and makes them an install admin with the operator key.
- **The devices are the quickstart's.** Three copies of the Linux sample, each with the serial connector, built with the new key's public half at each start. The quickstart and the image share the script that starts them.

## Consequences

- A browser must accept IoF's `Secure` session cookie over `http://localhost`, as Chromium and Firefox do.
- Published as `ghcr.io/<owner>/<repository>-try`, at each release's version and `latest`, for both architectures.
