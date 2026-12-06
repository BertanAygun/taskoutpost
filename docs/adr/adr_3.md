# ADR 3: Identity, family bootstrap, and task privacy

Status: Superseded
Date: 2026-12-05
Superseded by: [ADR 5](adr_5.md)

## Context

The app needs multiple users and OpenID sign-in. The first user should administer
the family without allowing an unattended public installation to be claimed by
an arbitrary visitor.

## Decision

Use OpenID Connect, with no local passwords, for one family per deployment.
Require deployment-controlled first-user bootstrap, then invitations or explicit
admin approval. Tasks, labels, and history are private to their owner; family
administration does not grant access to another user's task content.

## Development choices

- Identify users by issuer and subject. Use a maintained OIDC library, validated
  Authorization Code flows, and PKCE.
- Gate first enrollment with an operator-provided single-use secret; atomically
  create the initial admin and consume bootstrap authorization after sign-in.
- Use opaque server-side web sessions, protected cookies, and CSRF defenses.
  Native clients use the system browser and platform-secure credential storage;
  document native credential issuance/refresh/revocation before implementing it.
- Alternatives: public first-visitor enrollment, email-only identity matching,
  local passwords, embedded login WebViews, shared tasks by default, or
  multi-family hosting from the outset.

## Reasons

An existing identity provider avoids password management. Controlled bootstrap
and invitations prevent unintended enrollment. Owner-scoped data keeps
membership administration separate from access to private tasks.

## Consequences and verification

An OIDC provider must be configured separately. Bootstrap, last-admin protection,
invitation expiry, session revocation, and every owner-scoped operation require
automated tests. Shared assignments and multi-family hosting need later designs.

Use protocol fixtures or a local test provider for routine tests, integration
tests for bootstrap races and authorization, and platform UI tests for sign-in.
No tests should need real user credentials or bypass production authorization.
