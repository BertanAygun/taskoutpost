---
name: runtime-log-analysis
description: Read and analyze a running Task Outpost server's logs through its GET /log endpoint (bootstrap secret as Bearer token). Use when diagnosing production or deployment problems such as sign-in failures, "This action is not permitted", OIDC errors, startup configuration, or 5xx responses.
---

# Runtime log analysis

A running Task Outpost server keeps its recent log lines in memory and serves
them at `GET <public_url>/log` ([ADR 16](../../../docs/adr/adr_16.md)). Use this
skill instead of asking for shell or Docker access to the host.

## Credentials and safety

- The endpoint requires `Authorization: Bearer <bootstrap secret>`, the
  deployment's `TASKOUTPOST_BOOTSTRAP_SECRET`. Ask the operator for the
  secret or for an environment variable or file that holds it. Never invent,
  print, echo, commit, or store the secret in files, memory, or summaries.
- Pass the secret through an environment variable, for example
  `TASKOUTPOST_LOG_TOKEN`, rather than literally on the command line, so it is
  not shown in transcripts.
- The endpoint is read-only. Logs exclude secrets, tokens, query strings, and
  task content by design. If a secret does appear, stop quoting the output and
  report it as a bug.
- The base URL is deployment-specific. Use the one the operator gives you; do
  not add real hosts to the repository.

## Fetching logs

PowerShell (Windows). Use `curl.exe`, not the `curl` alias:

```powershell
$base = 'https://tasks.example.com'          # operator-provided public_url
$auth = "Authorization: Bearer $env:TASKOUTPOST_LOG_TOKEN"
curl.exe -fsS -H $auth "$base/log"                       # recent buffer
curl.exe -fsS -D - -H $auth "$base/log?since=120"        # newer than a cursor
curl.exe -fsSN -H $auth "$base/log?follow=true"          # stream; Ctrl+C to stop
```

POSIX shell:

```sh
curl -fsS -H "Authorization: Bearer $TASKOUTPOST_LOG_TOKEN" "$BASE/log"
```

- The response is `text/plain`, one formatted `tracing` event per line, oldest
  first.
- The `X-Log-Cursor` response header holds the last line number. Pass it as
  `since` to fetch only newer lines, which is the robust way to poll.
- A line `-- earlier log lines were discarded from the buffer --` means lines
  were evicted before they could be read: poll more often or narrow `RUST_LOG`.
- `follow=true` streams until disconnected. It runs in the foreground, so in an
  agent shell use an async/background session, or prefer polling with `since`.
  Proxies may close idle streams.
- The buffer holds at most 10,000 lines (4 MiB), at most debug level, and is
  cleared on restart. Older output is only in `docker logs`.
- Never send the secret over a connection whose certificate fails validation
  (revoked, expired, wrong host, or untrusted). Do not use `--insecure`, `-k`,
  `--ssl-no-revoke`, or similar bypasses. First probe without credentials, for
  example `curl.exe -sS -o NUL <base>/api/v1/status`; if TLS fails, stop and
  ask the operator to renew or replace the certificate. Until it is fixed, the
  operator can run `docker logs <container>` on the host, or call `/log` from
  the host over loopback (`http://127.0.0.1:<published port>/log`), which does
  not cross the network.

Responses:

| Status | Meaning                                                              |
| ------ | -------------------------------------------------------------------- |
| `200`  | Log text.                                                            |
| `401`  | Missing or wrong secret (also logged as `Log access rejected`).      |
| `400`  | Unknown or invalid query parameter; only `since` and `follow` exist. |
| `404`  | The server predates ADR 16, or a proxy does not forward `/log`.      |

## Workflow

1. Check the server is reachable: `GET <base>/api/v1/status` returns
   `bootstrap_required` and the provider name without authentication.
2. Fetch `/log` and note the `X-Log-Cursor`.
3. Ask the operator to reproduce the problem, then fetch `/log?since=<cursor>`.
4. If there is too little detail, ask the operator to set
   `RUST_LOG=info,taskoutpost=debug`, recreate the container, and repeat. The
   startup line `Logging configured filter=...` confirms the filter in effect.
5. Report the relevant lines, the cause, and the concrete configuration or code
   fix. Quote only the lines you need.

## Interpreting common lines

- `Logging configured filter=info` while a different `RUST_LOG` was intended:
  the variable did not reach the process. The container was not recreated, or
  the env file is not attached. `RUST_LOG is invalid; using the default filter`
  means the value did not parse.
- `Public URL configured public_origin=...` is the origin the server expects.
  Browser requests must send exactly this `Origin`.
- `Request rejected: Origin does not match public_url expected=... received=...`
  is the cause of "This action is not permitted" on sign-in or any change.
  - If `expected` differs from the address in the browser, fix
    `TASKOUTPOST_PUBLIC_URL` (scheme, host, and any non-default port).
  - If `received` is `None` or different, the reverse proxy strips or rewrites
    the `Origin` header.
- `Sign-in rejected: bootstrap secret missing or incorrect`: the value entered
  in the browser does not match the deployment secret. Check for whitespace
  and that `_FILE` points to the intended file.
- `Request rejected: CSRF token does not match the session` (debug): stale web
  session or tab; sign in again.
- `OIDC sign-in rejected`: token validation failed at the provider callback.
  Compare the issuer, client ID, redirect URI (`<public_url>/auth/callback`),
  and the server clock.
- `Database operation failed`, or `Request ... status=5xx`: a server error;
  correlate with the method and path on the request line.
- `Configuration overridden by environment variables=[...]` lists which
  `TASKOUTPOST_*` variables were applied (names only).
- With debug enabled, `Request method=... path=... status=... elapsed_ms=...`
  shows each request by route template (for example `/api/v1/occurrences/{id}`).
  Query strings and path parameter values are intentionally omitted.
