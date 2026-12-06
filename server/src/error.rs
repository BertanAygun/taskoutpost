use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::Serialize;

pub struct AppError(pub StatusCode, pub &'static str);

#[derive(Serialize)]
struct ErrorBody {
    error: &'static str,
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        (self.0, Json(ErrorBody { error: self.1 })).into_response()
    }
}

impl From<sqlx::Error> for AppError {
    fn from(_: sqlx::Error) -> Self {
        tracing::error!("Database operation failed");
        Self(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Database operation failed",
        )
    }
}

pub type AppResult<T> = Result<T, AppError>;

pub fn invalid(message: &'static str) -> AppError {
    AppError(StatusCode::BAD_REQUEST, message)
}

pub fn forbidden() -> AppError {
    AppError(StatusCode::FORBIDDEN, "This action is not permitted")
}

pub fn unauthorized() -> AppError {
    AppError(StatusCode::UNAUTHORIZED, "Please sign in")
}
