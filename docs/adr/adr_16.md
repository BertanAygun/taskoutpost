# ADR 16: Runtime log diagnostics and operator log access

Status: Accepted
Date: 2026-12-07

Builds on [ADR 6](adr_6.md) (single container and process), [ADR 7](adr_7.md)
(bootstrap secret), and [ADR 14](adr_14.md) (configuration sources).

## Context

An operator reported two production problems. Raising `RUST_LOG` showed nothing
new in the Docker console, and entering the bootstrap key failed with "This
action is not permitted". The server logged almost nothing beyond startup. It
did not log requests, it rejected Origin and CSRF failures silently, and an
invalid `RUST_LOG` fell back to `info` without a message. The 403 comes from the
Origin check, which compares the browser `Origin` header with `public_url`. When
`public_url` does not match the address users open, or a reverse proxy rewrites
`Origin`, every browser mutation fails, and nothing showed which value was wrong.

Operators, and agents acting for them, also need to read logs without shell or
Docker access to the host.

## Decision

1. Startup logs the effective log filter and the configured public origin. An
   invalid `RUST_LOG` produces a warning instead of a silent fallback.
2. Origin rejections log a warning with the expected and received origins.
   Bootstrap-secret rejections log a warning. CSRF mismatches log at debug.
   Requests log method, matched route template (for example
   `/auth/native/{id}`), status, and duration at debug level (server errors at
   warn). Query strings and path parameter values are never logged: OIDC
   callbacks carry authorization codes in the query, and native sign-in request
   IDs are capabilities in the path.
3. The process keeps an in-memory, bounded ring buffer of formatted log lines,
   fed by a second `tracing` layer next to the console layer. `GET /log` returns
   these lines when called with `Authorization: Bearer <bootstrap secret>`.

## Development choices

- **Buffer.** `logs::LogBuffer` holds at most 10,000 lines and 4 MiB. Lines are
  truncated at 8 KiB on a character boundary. Each line gets an increasing
  sequence number. The buffer is not persisted; restarting the process clears it.
- **Level cap.** The global `RUST_LOG` filter applies to both layers. The buffer
  layer also caps at `DEBUG`, because dependencies can log protocol details,
  such as headers or token exchanges, at trace level. Those stay console-only.
- **Endpoint.** `GET /log` is outside `/api/v1`. It is an operator diagnostic,
  not part of the client API, and it is absent from the generated OpenAPI types.
  - Responses are `text/plain; charset=utf-8`, with an `X-Log-Cursor` header
    carrying the last sequence number.
  - `?since=<cursor>` returns only newer lines. If lines were evicted before
    they could be read, the response starts with a notice line. A cursor ahead
    of the buffer, for example from before a restart, replays the whole buffer.
  - `?follow=true` streams existing and new lines until the client disconnects
    or the server shuts down. Shutdown closes the buffer, so graceful shutdown
    is never blocked. The response sets `X-Accel-Buffering: no` so nginx does
    not buffer the stream.
  - Unknown query fields are rejected.
- **Authentication.** The bootstrap secret is the operator credential. It is
  already a required deployment secret of at least 32 bytes and is kept after
  bootstrap. Comparison follows the existing SHA-256 digest-equality pattern.
  A missing or wrong secret returns `401` with `WWW-Authenticate: Bearer` and a
  log warning. The endpoint is a bearer-only GET, so cookies, CSRF tokens, and
  CORS are not involved. It grants no access to task data.
- **Content rules.** Log events must never include secrets, tokens, cookies,
  authorization codes, query strings, path parameter values, or task content.
  Origins, route templates, configuration variable names, and status codes are
  allowed.
- **Skill.** `.github\skills\runtime-log-analysis\SKILL.md` documents how an
  agent fetches, polls, and follows logs and how to interpret common messages,
  without embedding secrets or deployment hosts.

## Reasons

An in-process buffer keeps the one-container, one-process deployment (ADR 6). It
needs no log files on `/data`, no extra service, and no Docker socket access.
Reusing the bootstrap secret avoids adding a new credential type before MCP
integration keys (ADR 11) exist. Logging both origins turns the most common
reverse-proxy misconfiguration into a one-line diagnosis.

Alternatives considered:
- Writing log files to `/data`: needs rotation and grows the volume.
- An admin-session endpoint: unusable before bootstrap, which is when
  diagnostics are most needed.
- Per-user API keys: not designed yet.

## Verification

- Unit tests cover buffer bounds, eviction notices, truncation, and the writer
  recording one line per event.
- API tests cover:
  - `401` for a missing, wrong, or empty secret;
  - plain-text batches and cursors, restart replay, and unknown-field rejection;
  - follow streaming of new lines, ending on close, with the no-buffering header;
  - Origin and bootstrap rejections logged with the expected origin, without
    the guessed secret, callback query values, or native request IDs.
