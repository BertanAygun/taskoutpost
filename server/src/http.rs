use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
};
use serde::{Deserialize, Serialize};

use crate::{
    AppState, auth,
    error::{AppError, AppResult, invalid},
    models::{AccountStatus, Role, Task, User, timestamp},
};

#[derive(Serialize)]
pub struct Status {
    bootstrap_required: bool,
    provider_name: String,
}

pub async fn status(State(state): State<AppState>) -> AppResult<Json<Status>> {
    let initialized: bool = sqlx::query_scalar("SELECT bootstrapped FROM app_state WHERE id = 1")
        .fetch_one(&state.pool)
        .await?;
    Ok(Json(Status {
        bootstrap_required: !initialized,
        provider_name: state.config.oidc.display_name.clone(),
    }))
}

pub async fn health(State(state): State<AppState>) -> AppResult<&'static str> {
    sqlx::query("SELECT 1").execute(&state.pool).await?;
    Ok("ok")
}

#[derive(Serialize)]
pub struct Me {
    user: User,
    csrf_token: String,
}

pub async fn me(State(state): State<AppState>, headers: HeaderMap) -> AppResult<Json<Me>> {
    let session = auth::session(&state, &headers).await?;
    Ok(Json(Me {
        user: session.user,
        csrf_token: session.csrf_token,
    }))
}

fn validate_text(value: &str, max: usize, message: &'static str) -> AppResult<String> {
    let value = value.trim();
    if value.is_empty() || value.chars().count() > max || value.chars().any(char::is_control) {
        return Err(invalid(message));
    }
    Ok(value.to_owned())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileUpdate {
    display_name: String,
}

pub async fn update_profile(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<ProfileUpdate>,
) -> AppResult<Json<User>> {
    let session = auth::mutation(&state, &headers).await?;
    let name = validate_text(
        &request.display_name,
        100,
        "Display name must contain 1 to 100 characters",
    )?;
    let user = sqlx::query_as::<_, User>(
        "UPDATE users SET display_name = ?, custom_display_name = 1 WHERE id = ? RETURNING *",
    )
    .bind(name)
    .bind(session.user.id)
    .fetch_one(&state.pool)
    .await?;
    Ok(Json(user))
}

pub async fn users(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> AppResult<Json<Vec<User>>> {
    let session = auth::session(&state, &headers).await?;
    auth::require_admin(&session)?;
    let users = sqlx::query_as("SELECT * FROM users ORDER BY created_at, id")
        .fetch_all(&state.pool)
        .await?;
    Ok(Json(users))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UserUpdate {
    role: Role,
    status: AccountStatus,
}

pub async fn update_user(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(request): Json<UserUpdate>,
) -> AppResult<Json<User>> {
    let session = auth::mutation(&state, &headers).await?;
    auth::require_admin(&session)?;
    let mut tx = state.pool.begin().await?;
    // Serialize admin changes before counting active admins.
    sqlx::query("UPDATE app_state SET bootstrapped = bootstrapped WHERE id = 1")
        .execute(&mut *tx)
        .await?;
    let current = sqlx::query_as::<_, User>("SELECT * FROM users WHERE id = ?")
        .bind(&id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(AppError(StatusCode::NOT_FOUND, "User not found"))?;
    let still_admin: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM users WHERE id = ? AND role = 'admin' AND status = 'active')",
    )
    .bind(&session.user.id)
    .fetch_one(&mut *tx)
    .await?;
    if !still_admin {
        return Err(crate::error::forbidden());
    }
    if current.role == Role::Admin
        && current.status == AccountStatus::Active
        && (request.role != Role::Admin || request.status != AccountStatus::Active)
    {
        let count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM users WHERE role = 'admin' AND status = 'active'",
        )
        .fetch_one(&mut *tx)
        .await?;
        if count <= 1 {
            return Err(AppError(
                StatusCode::CONFLICT,
                "The last active admin cannot be removed",
            ));
        }
    }
    let user =
        sqlx::query_as::<_, User>("UPDATE users SET role = ?, status = ? WHERE id = ? RETURNING *")
            .bind(request.role)
            .bind(request.status)
            .bind(&id)
            .fetch_one(&mut *tx)
            .await?;
    if request.status != AccountStatus::Active {
        sqlx::query("DELETE FROM sessions WHERE user_id = ?")
            .bind(&id)
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM native_requests WHERE user_id = ?")
            .bind(&id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(Json(user))
}

pub async fn tasks(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> AppResult<Json<Vec<Task>>> {
    let session = auth::session(&state, &headers).await?;
    let tasks =
        sqlx::query_as("SELECT * FROM tasks WHERE owner_id = ? ORDER BY created_at DESC, id")
            .bind(session.user.id)
            .fetch_all(&state.pool)
            .await?;
    Ok(Json(tasks))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewTask {
    title: String,
}

pub async fn create_task(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<NewTask>,
) -> AppResult<(StatusCode, Json<Task>)> {
    let session = auth::mutation(&state, &headers).await?;
    let title = validate_text(
        &request.title,
        500,
        "Title must contain 1 to 500 characters",
    )?;
    let task = sqlx::query_as(
        "INSERT INTO tasks (id, owner_id, title, created_at) VALUES (?, ?, ?, ?) RETURNING *",
    )
    .bind(uuid::Uuid::new_v4().to_string())
    .bind(session.user.id)
    .bind(title)
    .bind(timestamp())
    .fetch_one(&state.pool)
    .await?;
    Ok((StatusCode::CREATED, Json(task)))
}

pub async fn complete_task(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> AppResult<Json<Task>> {
    let session = auth::mutation(&state, &headers).await?;
    let task = sqlx::query_as(
        "UPDATE tasks SET completed_at = COALESCE(completed_at, ?) \
         WHERE id = ? AND owner_id = ? RETURNING *",
    )
    .bind(timestamp())
    .bind(id)
    .bind(session.user.id)
    .fetch_optional(&state.pool)
    .await?
    .ok_or(AppError(StatusCode::NOT_FOUND, "Task not found"))?;
    Ok(Json(task))
}
