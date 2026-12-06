# ADR 11: HTTP MCP and per-user integration keys

Status: Proposed
Date: 2026-12-06
Extends the credential separation in [ADR 8](adr_8.md).

## Context

The user wants an HTTP MCP path alongside the web frontend, authenticated by a
random per-user API key managed from Profile. Integration credentials must not
be browser cookies, native sessions, provider tokens, or deployment secrets.
Admin membership must not grant access to anyone else's tasks through MCP.

## Decision

Propose a same-origin Rust `/mcp` endpoint using a maintained SDK and stateless
Streamable HTTP, initially targeting protocol version `2025-11-25`. Authenticate
every request using a dedicated `Authorization: Bearer` API key. This is a custom
preconfigured-key integration, not the MCP OAuth authorization flow; clients must
support supplying that header. See [the data/API design](../data-api-design.md)
for transport details, tool contracts, key lifecycle, and limits.

Profile's first MCP-access visit provisions a random key through an authenticated
web POST and displays it once. Later visits show metadata and explicit
rotation/revocation controls. Store only a hash of the high-entropy key; a lost
key is rotated, not retrieved. Support one active key per user, a read/read-write
scope enum, optional expiry, and atomic revocation on user disablement.

## Development choices

- Keep the endpoint in the existing Rust process/container, not React or an
  extra Node service. Share owner-scoped domain operations with REST.
- Initially expose list/get/preview/create/complete tools only, with bounded
  schemas and the same recurrence/idempotency rules as REST.
- Require active cookie authentication and CSRF for key-management mutations;
  neither native credentials nor MCP keys can manage integration credentials.
- Reject cookies and present Origin headers on MCP; leave CORS closed. Require
  HTTPS outside explicit loopback development.
- Do not retain plaintext for later display, create keys on GET, embed them in
  URLs, or permit them on REST/native/browser authentication paths.
- Alternatives: provider bearer tokens, a shared deployment-wide secret,
  recoverable plaintext storage, or a full OAuth authorization server. OAuth
  interoperability may be a separate future increment.

## Reasons

Per-user credentials give integrations explicit, revocable owner-scoped access
without changing Pocket ID registration. One-time display avoids recoverable
credential storage. Sharing domain services prevents REST/MCP recurrence and
authorization drift. SDK-based transport avoids hand-written pseudo-MCP, while
the explicit compatibility target bounds the first implementation.

## Consequences and verification

This proposal adds no live endpoint or key yet. Clients that only support OAuth
cannot connect using this initial mechanism. Persistent keys outlive web logout;
Profile must explain their authority and revocation. UI, API, database migrations,
rate limits, sanitized logging, and protocol tests are required before delivery.

Verify real HTTP MCP with an SDK client, token-type separation, scope/ownership
denials, disabled users, provisioning/rotation races, limits, and equivalent
REST/MCP results. Playwright covers one-time key display and lifecycle through
Profile. Use generated test keys and temporary databases, never personal secrets.
