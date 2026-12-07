# ADR 14: Environment variable configuration overrides

Status: Accepted
Date: 2026-12-06

Amends [ADR 6](adr_6.md), which kept configuration in a JSON file and rejected
environment-only settings.

## Context

Docker and Compose users commonly configure containers with environment
variables and Compose secrets rather than a mounted file. Operators asked to set
`config.json` settings through environment variables. Configuration must remain
validated at startup, secrets must stay out of logs, and the JSON file must keep
working unchanged.

## Decision

Every configuration field can be set through an explicitly listed `TASKOUTPOST_*`
environment variable. Environment variables override values from the JSON file.
The JSON file becomes optional at the default path: if `/config/config.json` is
missing, the server starts from environment variables alone. A path given with
`--config` or `TASKOUTPOST_CONFIG` must exist.

## Development choices

- Variables, with single underscores: `TASKOUTPOST_BIND`, `TASKOUTPOST_PUBLIC_URL`,
  `TASKOUTPOST_DATABASE_DIRECTORY`, `TASKOUTPOST_BOOTSTRAP_SECRET`,
  `TASKOUTPOST_SESSION_HOURS`, `TASKOUTPOST_ALLOW_INSECURE_LOOPBACK`,
  `TASKOUTPOST_OIDC_ISSUER`, `TASKOUTPOST_OIDC_CLIENT_ID`,
  `TASKOUTPOST_OIDC_CLIENT_SECRET`, and `TASKOUTPOST_OIDC_DISPLAY_NAME`.
- The two secrets also accept `_FILE` variants that read the value from a file,
  such as a Compose secret, with trailing line breaks trimmed.
- Overrides are merged into the parsed JSON object before typed deserialization,
  so the same validation, required fields, and defaults apply to both sources.
- Startup fails when a variable is empty, when both a variable and its `_FILE`
  variant are set, when a value has the wrong type, or when a `_FILE` cannot be
  read. Errors name the variable, never the value; config type errors do not
  echo values.
- Startup logs the names of applied variables only.
- The variable list is fixed. Unknown `TASKOUTPOST_*` variables are ignored
  because test harnesses use that prefix; a typo usually still surfaces as a
  missing required field.
- The Docker image no longer sets `TASKOUTPOST_CONFIG`, so the default file stays
  optional in containers. `bind` and `database_directory` have no image defaults,
  because image environment would silently override values in a mounted file.
- `deploy/compose.example.yaml` runs the published image with settings from
  `deploy/stack.env` (Portainer's stack env file name) and Compose secrets and no `/config` mount; the repository's
  `compose.yaml` makes the `/config` mount optional (creating a missing folder)
  and reads an optional, Git-ignored `taskoutpost.env` described by
  `taskoutpost.example.env`.
- Alternatives: generic double-underscore mapping of any nested key (harder to
  document and validate), treating empty values as unset (hides missing Compose
  interpolation), or file-only configuration (ADR 6's original choice).

## Reasons

An explicit list keeps configuration documented, testable, and reviewable.
Precedence for environment variables matches common container practice and lets
one image or file be adjusted per deployment. `_FILE` variants avoid exposing
secrets through `docker inspect` or process environments.

## Consequences and verification

Plain secret variables are visible to anyone who can inspect the container; the
documentation recommends the file or `_FILE` variants. Type errors from the JSON
file no longer report a line number; syntax errors still do.

Rust tests cover file plus override precedence, `_FILE` reading with CRLF
trimming, env-only startup with a missing optional file, a required missing file,
empty, conflicting, malformed, and unreadable values without leaking them, and
the reported variable names. The CI Docker smoke test signs in with the OIDC
issuer from an environment variable and the client secret from a `_FILE`, and CI
validates the sample Compose file.
