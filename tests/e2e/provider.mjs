import http from "node:http";
import { randomBytes, createHash, timingSafeEqual } from "node:crypto";
import { exportJWK, generateKeyPair, SignJWT } from "jose";

export const clientId = "taskoutpost-e2e";
export const clientSecret = "local-protocol-fixture-secret";
export const bootstrapSecret = "local-e2e-bootstrap-secret-at-least-32-bytes";

const escape = (text) =>
  text.replace(
    /[&<>"']/g,
    (c) =>
      ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[
        c
      ],
  );

async function readBody(request) {
  let value = "";
  for await (const chunk of request) {
    value += chunk;
    if (value.length > 16_384) throw new Error("Request too large");
  }
  return new URLSearchParams(value);
}

// Protocol fixture only: never imported by the application or its release artifacts.
export async function startProvider({
  port = 4311,
  appUrl = "http://127.0.0.1:4310",
} = {}) {
  const origin = `http://127.0.0.1:${port}`;
  const issuer = origin;
  const redirectUri = `${appUrl}/auth/callback`;
  const keys = await generateKeyPair("RS256", { extractable: true });
  const wrongKeys = await generateKeyPair("RS256");
  const jwk = {
    ...(await exportJWK(keys.publicKey)),
    kid: "fixture-key",
    use: "sig",
    alg: "RS256",
  };
  const rotatedJwk = {
    ...(await exportJWK(wrongKeys.publicKey)),
    kid: "rotated-key",
    use: "sig",
    alg: "RS256",
  };
  let rotated = false;
  const transactions = new Map();
  const codes = new Map();
  const server = http.createServer(async (req, res) => {
    function json(status, value) {
      res.writeHead(status, {
        "Content-Type": "application/json",
        "Cache-Control": "no-store",
      });
      res.end(JSON.stringify(value));
    }
    try {
      const url = new URL(req.url, origin);
      if (
        req.method === "GET" &&
        url.pathname === "/.well-known/openid-configuration"
      ) {
        return json(200, {
          issuer,
          authorization_endpoint: `${origin}/authorize`,
          token_endpoint: `${origin}/token`,
          jwks_uri: `${origin}/.well-known/jwks.json`,
          response_types_supported: ["code"],
          subject_types_supported: ["public"],
          id_token_signing_alg_values_supported: ["RS256"],
          token_endpoint_auth_methods_supported: ["client_secret_basic"],
          code_challenge_methods_supported: ["S256"],
          scopes_supported: ["openid", "profile", "email"],
        });
      }
      if (req.method === "GET" && url.pathname === "/.well-known/jwks.json") {
        return json(200, { keys: rotated ? [jwk, rotatedJwk] : [jwk] });
      }
      if (req.method === "GET" && url.pathname === "/authorize") {
        const params = url.searchParams;
        if (
          params.get("client_id") !== clientId ||
          params.get("redirect_uri") !== redirectUri ||
          params.get("response_type") !== "code" ||
          params.get("code_challenge_method") !== "S256" ||
          !params.get("nonce") ||
          !params.get("state") ||
          !params.get("code_challenge")
        ) {
          return json(400, { error: "invalid_request" });
        }
        const transaction = randomBytes(24).toString("base64url");
        transactions.set(transaction, { params, expires: Date.now() + 60_000 });
        res.writeHead(200, {
          "Content-Type": "text/html; charset=utf-8",
          "Cache-Control": "no-store",
        });
        return res.end(`<!doctype html><html lang="en"><title>Local test identity provider</title>
          <h1>Local test identity provider</h1><form action="/authorize" method="post">
          <input type="hidden" name="transaction" value="${escape(transaction)}">
          <label for="username">Test identity</label><input id="username" name="username" required>
          <button>Continue</button></form></html>`);
      }
      if (req.method === "POST" && url.pathname === "/authorize") {
        const form = await readBody(req);
        const transaction = transactions.get(form.get("transaction"));
        transactions.delete(form.get("transaction"));
        const username = form.get("username") ?? "";
        if (
          !transaction ||
          transaction.expires < Date.now() ||
          !/^[a-z][a-z0-9-]{0,40}$/.test(username)
        ) {
          return json(400, { error: "invalid_request" });
        }
        const code = randomBytes(24).toString("base64url");
        if (username === "rotated-key") rotated = true;
        codes.set(code, {
          params: transaction.params,
          username,
          expires: Date.now() + 60_000,
        });
        const redirect = new URL(redirectUri);
        redirect.searchParams.set("state", transaction.params.get("state"));
        redirect.searchParams.set("code", code);
        res.writeHead(303, {
          Location: redirect.toString(),
          "Cache-Control": "no-store",
        });
        return res.end();
      }
      if (req.method === "POST" && url.pathname === "/token") {
        const expected = `Basic ${Buffer.from(`${clientId}:${clientSecret}`).toString("base64")}`;
        if (req.headers.authorization !== expected)
          return json(401, { error: "invalid_client" });
        const form = await readBody(req);
        const code = codes.get(form.get("code"));
        codes.delete(form.get("code"));
        if (
          !code ||
          code.expires < Date.now() ||
          form.get("grant_type") !== "authorization_code" ||
          form.get("redirect_uri") !== redirectUri
        )
          return json(400, { error: "invalid_grant" });
        const challenge = createHash("sha256")
          .update(form.get("code_verifier") ?? "")
          .digest("base64url");
        const expectedChallenge = code.params.get("code_challenge");
        if (
          challenge.length !== expectedChallenge.length ||
          !timingSafeEqual(
            Buffer.from(challenge),
            Buffer.from(expectedChallenge),
          )
        ) {
          return json(400, { error: "invalid_grant" });
        }
        const username = code.username;
        const invalid = username.startsWith("bad-");
        const claims = {
          nonce:
            username === "bad-nonce" ? "wrong-nonce" : code.params.get("nonce"),
          name: `${username.charAt(0).toUpperCase()}${username.slice(1)} User`,
          ...(username === "bad-email"
            ? {}
            : { email: `${username}@example.test`, email_verified: true }),
        };
        const now = Math.floor(Date.now() / 1000);
        const token = await new SignJWT(claims)
          .setProtectedHeader({
            alg: "RS256",
            kid: username === "rotated-key" ? "rotated-key" : "fixture-key",
          })
          .setSubject(username)
          .setIssuer(
            username === "bad-issuer" ? "https://wrong.example/" : issuer,
          )
          .setAudience(username === "bad-audience" ? "other-client" : clientId)
          .setIssuedAt(now)
          .setExpirationTime(username === "bad-expiry" ? now - 60 : now + 300)
          .sign(
            username === "bad-signature" || username === "rotated-key"
              ? wrongKeys.privateKey
              : keys.privateKey,
          );
        return json(200, {
          access_token: randomBytes(32).toString("base64url"),
          token_type: "Bearer",
          expires_in: 300,
          id_token: token,
          scope: invalid ? "openid profile email" : code.params.get("scope"),
        });
      }
      json(404, { error: "not_found" });
    } catch {
      json(500, { error: "fixture_error" });
    }
  });
  await new Promise((resolve, reject) => {
    server.once("error", reject);
    server.listen(port, "127.0.0.1", resolve);
  });
  return {
    issuer,
    close: async () => {
      server.closeAllConnections();
      await new Promise((resolve, reject) =>
        server.close((error) => (error ? reject(error) : resolve())),
      );
    },
  };
}
