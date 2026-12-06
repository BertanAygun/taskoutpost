# ADR 5: Pocket ID-compatible authentication and user management

Status: Accepted

Native-client authentication is subsequently defined by [ADR 8](adr_8.md);
the browser/OIDC and account decisions here remain in force.
Date: 2026-12-05
Supersedes: [ADR 3](adr_3.md)

## Context

The first working version prioritizes OpenID Connect sign-in, especially Pocket
ID, and user management with display names and email addresses.

## Decision

Use the maintained Rust `openidconnect` library with issuer discovery,
Authorization Code flow, client-secret authentication, PKCE S256, state, and
nonce validation. Request `openid profile email`. Do not implement passwords.

## Development choices

- Register Task Outpost as a confidential Pocket ID client with the exact
  callback `<public_url>/auth/callback`; allow the appropriate Pocket ID groups.
- Use verified ID token claims for identity and initial profile information.
  Require an email claim; email is provider-controlled, not an account key.
  Identify users uniquely by `(issuer, subject)`.
- Preserve the exact issuer string and refresh discovery/signing keys on callback
  so Pocket ID issuers without trailing slashes and key rotation work correctly.
- Require a config-supplied bootstrap secret before the first-admin login.
  Consume bootstrap atomically in SQLite after successful token verification.
- Later sign-ins create pending accounts, without an authenticated session.
  An active admin approves them through the user-management UI. Admins may
  change roles and disable users, but cannot remove the last active admin.
- Users can edit their local display name. Email refreshes from the provider at
  sign-in; local display-name edits survive subsequent sign-ins.
- Store hashed opaque session tokens and short-lived, browser-bound login
  attempts in SQLite. Protect mutations with same-origin checks and CSRF tokens.
  Use HttpOnly, SameSite=Lax cookies, Secure for HTTPS deployments.
- Alternatives: public enrollment, email-only identity, invitations in v0.1,
  browser-stored bearer tokens, or provider-specific authentication.

## Reasons

Pocket ID implements standard OIDC, so discovery avoids hard-coded provider
endpoints. Pending approval is a smaller user-management slice than invitations
while preventing uncontrolled membership. Server-side sessions are revocable and
keep provider credentials out of the browser.

## Consequences and verification

OIDC must be reachable by both the app server and browser. Disabling users
revokes sessions; role changes take effect on subsequent API requests. Signing
out ends only the Task Outpost session, not the provider session. Provider
access/refresh tokens are not retained. Native authentication remains future work.

Test real signed OIDC responses using a local protocol fixture, including PKCE,
nonce, issuer/audience/signature/expiry validation, replay, callback browser
binding, bootstrap races, approvals, CSRF, revocation, and cross-user isolation.
