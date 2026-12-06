use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Redirect, Response},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::FromRow;

use crate::{
    AppState, auth,
    error::{AppError, AppResult, forbidden, invalid, unauthorized},
};

const LIFETIME: i64 = 600;

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Platform {
    Android,
    Windows,
}

impl Platform {
    fn as_str(&self) -> &'static str {
        match self {
            Self::Android => "android",
            Self::Windows => "windows",
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Start {
    platform: Platform,
    code_challenge: String,
}

#[derive(Serialize)]
struct Started {
    request_id: String,
    verification_uri: String,
    verification_code: String,
    expires_in: i64,
    interval: u8,
}

fn native_only(headers: &HeaderMap) -> AppResult<()> {
    if headers.contains_key(header::ORIGIN) || headers.contains_key(header::COOKIE) {
        return Err(forbidden());
    }
    Ok(())
}

fn valid_challenge(value: &str) -> bool {
    value.len() == 43
        && URL_SAFE_NO_PAD
            .decode(value)
            .is_ok_and(|bytes| bytes.len() == 32)
}

fn comparison(id: &str) -> String {
    auth::hash(id)[..8].to_ascii_uppercase()
}

pub async fn start(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<Start>,
) -> AppResult<Response> {
    native_only(&headers)?;
    if !valid_challenge(&request.code_challenge) {
        return Err(invalid("A valid S256 code challenge is required"));
    }
    let now = chrono::Utc::now().timestamp();
    let mut tx = state.pool.begin().await?;
    sqlx::query("DELETE FROM native_requests WHERE expires_at <= ?")
        .bind(now)
        .execute(&mut *tx)
        .await?;
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM native_requests")
        .fetch_one(&mut *tx)
        .await?;
    if count >= 1000 {
        return Err(AppError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "rate_limited",
            "Too many sign-in requests; try later",
        ));
    }
    let id = auth::random_token();
    sqlx::query(
        "INSERT INTO native_requests (id_hash, challenge, platform, expires_at) VALUES (?, ?, ?, ?)",
    )
    .bind(auth::hash(&id))
    .bind(request.code_challenge)
    .bind(request.platform.as_str())
    .bind(now + LIFETIME)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok((
        StatusCode::CREATED,
        Json(Started {
            verification_uri: format!("{}/auth/native/{id}", state.config.origin()),
            verification_code: comparison(&id),
            request_id: id,
            expires_in: LIFETIME,
            interval: 2,
        }),
    )
        .into_response())
}

pub async fn open(State(state): State<AppState>, Path(id): Path<String>) -> AppResult<Response> {
    let exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM native_requests WHERE id_hash = ? AND expires_at > ?)",
    )
    .bind(auth::hash(&id))
    .bind(chrono::Utc::now().timestamp())
    .fetch_one(&state.pool)
    .await?;
    if !exists {
        return Err(invalid("This app sign-in request has expired"));
    }
    Ok((
        [(
            header::SET_COOKIE,
            auth::set_cookie(&state, "native", &id, LIFETIME),
        )],
        Redirect::to("/"),
    )
        .into_response())
}

#[derive(Serialize, FromRow)]
struct Pending {
    platform: String,
    expires_at: i64,
    approved: bool,
    #[sqlx(skip)]
    verification_code: String,
}

pub async fn pending(State(state): State<AppState>, headers: HeaderMap) -> AppResult<Response> {
    let Some(id) = auth::cookie_value(&state, &headers, "native") else {
        return Ok(StatusCode::NO_CONTENT.into_response());
    };
    let request = sqlx::query_as::<_, Pending>(
        "SELECT platform, expires_at, user_id IS NOT NULL AS approved FROM native_requests \
         WHERE id_hash = ? AND expires_at > ?",
    )
    .bind(auth::hash(&id))
    .bind(chrono::Utc::now().timestamp())
    .fetch_optional(&state.pool)
    .await?;
    Ok(match request {
        Some(mut request) => {
            request.verification_code = comparison(&id);
            Json(request).into_response()
        }
        None => StatusCode::NO_CONTENT.into_response(),
    })
}

pub async fn approve(State(state): State<AppState>, headers: HeaderMap) -> AppResult<StatusCode> {
    let session = auth::mutation(&state, &headers).await?;
    if session.native {
        return Err(forbidden());
    }
    let id = auth::cookie_value(&state, &headers, "native").ok_or_else(unauthorized)?;
    let result = sqlx::query(
        "UPDATE native_requests SET user_id = ? \
         WHERE id_hash = ? AND expires_at > ? AND user_id IS NULL \
         AND EXISTS(SELECT 1 FROM users WHERE id = ? AND status = 'active')",
    )
    .bind(&session.user.id)
    .bind(auth::hash(&id))
    .bind(chrono::Utc::now().timestamp())
    .bind(&session.user.id)
    .execute(&state.pool)
    .await?;
    if result.rows_affected() != 1 {
        return Err(invalid("The request has expired or was already approved"));
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Redeem {
    request_id: String,
    code_verifier: String,
}

#[derive(FromRow)]
struct Redeemable {
    user_id: Option<String>,
}

#[derive(Serialize)]
struct Credential {
    token: String,
    expires_at: i64,
}

pub async fn token(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<Redeem>,
) -> AppResult<Response> {
    native_only(&headers)?;
    if !(43..=128).contains(&request.code_verifier.len())
        || !request
            .code_verifier
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-._~".contains(&c))
    {
        return Err(invalid("Invalid code verifier"));
    }
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(request.code_verifier.as_bytes()));
    let now = chrono::Utc::now().timestamp();
    let mut tx = state.pool.begin().await?;
    // Take the write lock before reading so concurrent redemptions cannot mint two sessions.
    sqlx::query("DELETE FROM native_requests WHERE expires_at <= ?")
        .bind(now)
        .execute(&mut *tx)
        .await?;
    let flow = sqlx::query_as::<_, Redeemable>(
        "SELECT user_id FROM native_requests WHERE id_hash = ? AND challenge = ?",
    )
    .bind(auth::hash(&request.request_id))
    .bind(challenge)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(unauthorized)?;
    let Some(user) = flow.user_id else {
        return Ok(StatusCode::ACCEPTED.into_response());
    };
    let active: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM users WHERE id = ? AND status = 'active')")
            .bind(&user)
            .fetch_one(&mut *tx)
            .await?;
    if !active {
        return Err(unauthorized());
    }
    let token = auth::random_token();
    let expires_at = now + i64::from(state.config.session_hours) * 3600;
    sqlx::query(
        "INSERT INTO sessions (token_hash, user_id, csrf_token, expires_at, kind) \
         VALUES (?, ?, '', ?, 'native')",
    )
    .bind(auth::hash(&token))
    .bind(user)
    .bind(expires_at)
    .execute(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM native_requests WHERE id_hash = ?")
        .bind(auth::hash(&request.request_id))
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Json(Credential { token, expires_at }).into_response())
}
