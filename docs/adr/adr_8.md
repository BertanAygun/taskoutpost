# ADR 8: Native browser approval and revocable app sessions

Status: Accepted

## Context

Android and Windows need the existing Pocket ID sign-in, bootstrap, pending-user
approval, and account rules without distributing the confidential OIDC secret.
The deployment should not require additional provider clients or callback URLs.
Browser cookies and CSRF tokens must not become native bearer credentials.

## Decision

Keep the existing server-side OIDC Authorization Code + S256 PKCE flow. Native
apps open the system browser to a short-lived, server-mediated approval request.
The app generates a cryptographically random RFC 7636 verifier and sends only its
S256 challenge when starting the request. The browser receives a separate random
request ID, never the verifier, provider tokens, or an API credential.

The browser uses the normal web sign-in, including first-admin bootstrap and
pending-account approval. An active user must explicitly approve the named app;
both screens display a matching verification code. Approval requires the web
session's Origin and CSRF token. Merely opening a link does not approve anything.
The app polls every two seconds with the request ID and verifier, for at most ten
minutes. Successful redemption atomically consumes the request and creates a
separate opaque bearer session. This is a Task Outpost handoff protocol, not an
implementation of the provider's OAuth device authorization grant.

Sessions expire after the configured `session_hours`, have no refresh token, and
are revoked by sign-out or account disablement. Store only token hashes on the
server. Distinguish web and native sessions in the database: a web cookie cannot
be replayed as a bearer token, or vice versa. Bearer requests must omit Origin;
cookie mutations retain their existing Origin/CSRF checks. Native credentials
never pass through the browser or a callback URL.

Android stores the credential with AES-GCM using an Android Keystore key and
disables app backup. Windows uses Credential Locker. Both reject non-HTTPS
servers except explicit loopback development, disallow HTTP redirects in API
clients, and clear credentials after expiry/revocation.

## Development choices and reasons

- Reuse the configured confidential Pocket ID client; its secret stays solely in
  the server's ignored configuration.
- Prefer explicit browser approval and verifier-bound polling to custom URI
  schemes, loopback listeners, embedded WebViews, or clipboard tokens.
- Do not embed a web session, use browser local storage, accept provider tokens
  directly as API credentials, or weaken browser CSRF protection.
- Keep requests short-lived, one-use, and bounded in number. Show a comparison
  code to help users reject unsolicited approval links.

## Consequences and verification

Users return to the native app after approving in their browser. This extra step
avoids platform-specific redirect registrations in v0.1. Cancellation stops
polling; abandoned requests expire. Notifications, background sync, offline
editing, and refresh tokens remain future work.

API tests cover verifier binding, explicit approval, replay, expiry, concurrent
redemption, cookie/bearer separation, account revocation, and private task access.
Playwright covers real OIDC sign-in and approval before native token redemption.
Native UI tests exercise sign-in progress, task history, profile, and admin flows
with controlled test identities, never a personal provider or live credentials.
