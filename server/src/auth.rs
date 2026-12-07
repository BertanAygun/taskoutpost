use axum::{
    Json,
    extract::{Query, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Redirect, Response},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use openidconnect::{CsrfToken, Nonce, PkceCodeChallenge, Scope, core::CoreAuthenticationFlow};
use rand::{RngCore, rngs::OsRng};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::FromRow;

use crate::{
    AppState,
    error::{AppError, AppResult, forbidden, invalid, unauthorized},
    models::{AccountStatus, Role, User},
};

pub fn random_token() -> String {
    let mut bytes = [0_u8; 32];
    OsRng.fill_bytes(&mut bytes);
    URL_SAFE_NO_PAD.encode(bytes)
}

pub fn hash(value: &str) -> String {
    format!("{:x}", Sha256::digest(value.as_bytes()))
}

fn cookie_name(state: &AppState, purpose: &str) -> String {
    let prefix = if state.config.secure_cookies() {
        "__Host-"
    } else {
        ""
    };
    format!("{prefix}taskoutpost_{purpose}")
}

pub fn cookie_value(state: &AppState, headers: &HeaderMap, purpose: &str) -> Option<String> {
    let name = cookie_name(state, purpose);
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|header| header.to_str().ok())
        .flat_map(|header| header.split(';'))
        .filter_map(|part| part.trim().split_once('='))
        .find_map(|(key, value)| (key == name).then(|| value.to_owned()))
}

pub(crate) fn set_cookie(state: &AppState, purpose: &str, value: &str, max_age: i64) -> String {
    let secure = if state.config.secure_cookies() {
        "; Secure"
    } else {
        ""
    };
    format!(
        "{}={value}; Path=/; HttpOnly; SameSite=Lax; Max-Age={max_age}{secure}",
        cookie_name(state, purpose)
    )
}

pub fn check_origin(state: &AppState, headers: &HeaderMap) -> AppResult<()> {
    let received = headers.get(header::ORIGIN).and_then(|h| h.to_str().ok());
    let expected = state.config.origin();
    if received != Some(expected.as_str()) {
        // Origins are not secret; this usually means public_url or the proxy is misconfigured.
        tracing::warn!(
            expected = %expected,
            received = ?received.map(|origin| origin.chars().take(200).collect::<String>()),
            "Request rejected: Origin does not match public_url"
        );
        return Err(forbidden());
    }
    Ok(())
}

pub struct Session {
    pub user: User,
    pub csrf_token: String,
    pub token_hash: String,
    pub native: bool,
}

pub async fn session(state: &AppState, headers: &HeaderMap) -> AppResult<Session> {
    let (token, native) = if let Some(value) = headers.get(header::AUTHORIZATION) {
        if headers.contains_key(header::ORIGIN) || headers.contains_key(header::COOKIE) {
            return Err(forbidden());
        }
        let token = value
            .to_str()
            .ok()
            .and_then(|value| value.strip_prefix("Bearer "))
            .filter(|value| !value.is_empty())
            .ok_or_else(unauthorized)?;
        (token.to_owned(), true)
    } else {
        (
            cookie_value(state, headers, "session").ok_or_else(unauthorized)?,
            false,
        )
    };
    let token_hash = hash(&token);
    let user = sqlx::query_as::<_, User>(
        "SELECT users.* FROM users JOIN sessions ON users.id = sessions.user_id \
         WHERE sessions.token_hash = ? AND sessions.expires_at > ? AND users.status = 'active' \
         AND sessions.kind = ?",
    )
    .bind(&token_hash)
    .bind(chrono::Utc::now().timestamp())
    .bind(if native { "native" } else { "web" })
    .fetch_optional(&state.pool)
    .await?
    .ok_or_else(unauthorized)?;
    let csrf_token = sqlx::query_scalar("SELECT csrf_token FROM sessions WHERE token_hash = ?")
        .bind(&token_hash)
        .fetch_optional(&state.pool)
        .await?
        .ok_or_else(unauthorized)?;
    Ok(Session {
        user,
        csrf_token,
        token_hash,
        native,
    })
}

pub async fn mutation(state: &AppState, headers: &HeaderMap) -> AppResult<Session> {
    if !headers.contains_key(header::AUTHORIZATION) {
        check_origin(state, headers)?;
    }
    let session = session(state, headers).await?;
    if session.native {
        return Ok(session);
    }
    let supplied = headers
        .get("x-csrf-token")
        .and_then(|header| header.to_str().ok())
        .ok_or_else(forbidden)?;
    if hash(supplied) != hash(&session.csrf_token) {
        tracing::debug!("Request rejected: CSRF token does not match the session");
        return Err(forbidden());
    }
    Ok(session)
}

pub fn require_admin(session: &Session) -> AppResult<()> {
    if session.user.role != Role::Admin {
        return Err(forbidden());
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoginRequest {
    pub bootstrap_secret: Option<String>,
}

#[derive(Serialize)]
pub struct LoginResponse {
    url: String,
}

pub async fn login(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<LoginRequest>,
) -> AppResult<Response> {
    check_origin(&state, &headers)?;
    let initialized: bool = sqlx::query_scalar("SELECT bootstrapped FROM app_state WHERE id = 1")
        .fetch_one(&state.pool)
        .await?;
    if !initialized
        && hash(request.bootstrap_secret.as_deref().unwrap_or_default())
            != hash(&state.config.bootstrap_secret)
    {
        tracing::warn!("Sign-in rejected: bootstrap secret missing or incorrect");
        return Err(AppError::new(
            StatusCode::FORBIDDEN,
            "bootstrap_secret_required",
            "The bootstrap secret is required",
        ));
    }
    let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();
    let (url, csrf, nonce) = state
        .oidc
        .client
        .authorize_url(
            CoreAuthenticationFlow::AuthorizationCode,
            CsrfToken::new_random,
            Nonce::new_random,
        )
        .add_scope(Scope::new("profile".into()))
        .add_scope(Scope::new("email".into()))
        .set_pkce_challenge(challenge)
        .url();
    let browser = random_token();
    let now = chrono::Utc::now().timestamp();
    sqlx::query("DELETE FROM login_attempts WHERE expires_at <= ?")
        .bind(now)
        .execute(&state.pool)
        .await?;
    sqlx::query("DELETE FROM sessions WHERE expires_at <= ?")
        .bind(now)
        .execute(&state.pool)
        .await?;
    sqlx::query(
        "INSERT INTO login_attempts \
         (state_hash, browser_hash, nonce, pkce_verifier, bootstrap, expires_at) \
         VALUES (?, ?, ?, ?, ?, ?)",
    )
    .bind(hash(csrf.secret()))
    .bind(hash(&browser))
    .bind(nonce.secret())
    .bind(verifier.secret())
    .bind(!initialized)
    .bind(now + 600)
    .execute(&state.pool)
    .await?;
    Ok((
        [(
            header::SET_COOKIE,
            set_cookie(&state, "login", &browser, 600),
        )],
        Json(LoginResponse {
            url: url.to_string(),
        }),
    )
        .into_response())
}

#[derive(Deserialize)]
pub struct Callback {
    state: Option<String>,
    code: Option<String>,
    error: Option<String>,
}

#[derive(FromRow)]
struct LoginAttempt {
    nonce: String,
    pkce_verifier: String,
    bootstrap: bool,
}

fn callback_result(state: &AppState, path: &str) -> Response {
    (
        [(header::SET_COOKIE, set_cookie(state, "login", "", 0))],
        Redirect::to(path),
    )
        .into_response()
}

pub async fn callback(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(request): Query<Callback>,
) -> AppResult<Response> {
    let browser = cookie_value(&state, &headers, "login").ok_or_else(unauthorized)?;
    let csrf = request
        .state
        .ok_or_else(|| invalid("Missing sign-in state"))?;
    let attempt = sqlx::query_as::<_, LoginAttempt>(
        "DELETE FROM login_attempts WHERE state_hash = ? AND browser_hash = ? \
         AND expires_at > ? RETURNING nonce, pkce_verifier, bootstrap",
    )
    .bind(hash(&csrf))
    .bind(hash(&browser))
    .bind(chrono::Utc::now().timestamp())
    .fetch_optional(&state.pool)
    .await?
    .ok_or_else(unauthorized)?;
    if request.error.is_some() {
        return Ok(callback_result(&state, "/?auth=failed"));
    }
    let code = request
        .code
        .ok_or_else(|| invalid("Missing sign-in code"))?;
    let identity = match state
        .oidc
        .identity(&state.config, code, attempt.pkce_verifier, attempt.nonce)
        .await
    {
        Ok(identity) => identity,
        Err(_) => {
            tracing::warn!("OIDC sign-in rejected");
            return Ok(callback_result(&state, "/?auth=failed"));
        }
    };
    let user = crate::storage::register_identity(
        &state.pool,
        state.config.oidc.issuer.as_str(),
        identity,
        attempt.bootstrap,
    )
    .await?;
    match user.status {
        AccountStatus::Pending => return Ok(callback_result(&state, "/?auth=pending")),
        AccountStatus::Disabled => return Ok(callback_result(&state, "/?auth=disabled")),
        AccountStatus::Active => {}
    }
    let token = random_token();
    let lifetime = i64::from(state.config.session_hours) * 3600;
    let mut tx = state.pool.begin().await?;
    if let Some(old) = cookie_value(&state, &headers, "session") {
        sqlx::query("DELETE FROM sessions WHERE token_hash = ?")
            .bind(hash(&old))
            .execute(&mut *tx)
            .await?;
    }
    sqlx::query(
        "INSERT INTO sessions (token_hash, user_id, csrf_token, expires_at) VALUES (?, ?, ?, ?)",
    )
    .bind(hash(&token))
    .bind(&user.id)
    .bind(random_token())
    .bind(chrono::Utc::now().timestamp() + lifetime)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    let mut response = callback_result(&state, "/");
    response.headers_mut().append(
        header::SET_COOKIE,
        set_cookie(&state, "session", &token, lifetime)
            .parse()
            .map_err(|_| crate::error::internal())?,
    );
    Ok(response)
}

pub async fn logout(State(state): State<AppState>, headers: HeaderMap) -> AppResult<Response> {
    let session = mutation(&state, &headers).await?;
    sqlx::query("DELETE FROM sessions WHERE token_hash = ?")
        .bind(session.token_hash)
        .execute(&state.pool)
        .await?;
    Ok((
        [(header::SET_COOKIE, set_cookie(&state, "session", "", 0))],
        StatusCode::NO_CONTENT,
    )
        .into_response())
}
