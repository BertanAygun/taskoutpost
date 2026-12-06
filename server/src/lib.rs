mod auth;
mod clock;
pub mod config;
mod error;
mod http;
mod models;
mod native;
mod occurrences;
mod oidc;
mod parser;
mod schedule;
mod storage;
mod task_api;

use std::sync::Arc;

use axum::{
    Router,
    extract::DefaultBodyLimit,
    http::{HeaderValue, header},
    routing::{get, patch, post},
};
use config::Config;
use sqlx::SqlitePool;
use tower_http::set_header::SetResponseHeaderLayer;

#[derive(Clone)]
struct AppState {
    config: Arc<Config>,
    pool: SqlitePool,
    oidc: Arc<oidc::Oidc>,
    clock: Arc<dyn clock::Clock>,
}

pub async fn application(config: Config) -> anyhow::Result<Router> {
    config.validate()?;
    let pool = storage::connect(&config).await?;
    let oidc = oidc::Oidc::discover(&config).await?;
    #[cfg(feature = "test-clock")]
    let manual = Arc::new(clock::ManualClock::default());
    #[cfg(feature = "test-clock")]
    let clock: Arc<dyn clock::Clock> = manual.clone();
    #[cfg(not(feature = "test-clock"))]
    let clock: Arc<dyn clock::Clock> = Arc::new(clock::SystemClock);
    let app = router(AppState {
        config: Arc::new(config),
        pool,
        oidc: Arc::new(oidc),
        clock,
    });
    #[cfg(feature = "test-clock")]
    let app = {
        tracing::warn!("test-clock is enabled; POST /test/clock can change scheduling time");
        app.merge(test_clock_router(manual))
    };
    Ok(app)
}

#[cfg(feature = "test-clock")]
fn test_clock_router(manual: Arc<clock::ManualClock>) -> Router {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct SetClock {
        now: Option<chrono::DateTime<chrono::Utc>>,
    }

    Router::new().route(
        "/test/clock",
        post(move |axum::Json(request): axum::Json<SetClock>| {
            manual.set(request.now);
            async { axum::http::StatusCode::NO_CONTENT }
        }),
    )
}

fn router(state: AppState) -> Router {
    Router::new()
        .route("/health", get(http::health))
        .route("/auth/login", post(auth::login))
        .route("/auth/callback", get(auth::callback))
        .route("/auth/logout", post(auth::logout))
        .route("/api/v1/status", get(http::status))
        .route("/api/v1/native/start", post(native::start))
        .route("/auth/native/{id}", get(native::open))
        .route(
            "/api/v1/native/request",
            get(native::pending).post(native::approve),
        )
        .route("/api/v1/native/token", post(native::token))
        .route("/api/v1/me", get(http::me).patch(http::update_profile))
        .route("/api/v1/users", get(http::users))
        .route("/api/v1/users/{id}", patch(http::update_user))
        .route("/api/v1/task-previews", post(task_api::preview))
        .route("/api/v1/task-definitions", post(task_api::create))
        .route("/api/v1/occurrences", get(task_api::list))
        .route("/api/v1/occurrences/{id}", get(task_api::get))
        .route(
            "/api/v1/occurrences/{id}/complete",
            post(task_api::complete),
        )
        .fallback(assets)
        .layer(DefaultBodyLimit::max(16 * 1024))
        .layer(SetResponseHeaderLayer::overriding(
            header::CACHE_CONTROL,
            HeaderValue::from_static("no-store"),
        ))
        .layer(SetResponseHeaderLayer::overriding(
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        ))
        .layer(SetResponseHeaderLayer::overriding(
            header::REFERRER_POLICY,
            HeaderValue::from_static("no-referrer"),
        ))
        .layer(SetResponseHeaderLayer::overriding(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static(
                "default-src 'self'; script-src 'self'; style-src 'self'; \
                 img-src 'self' data:; connect-src 'self'; frame-ancestors 'none'; \
                 base-uri 'none'; form-action 'self'",
            ),
        ))
        .with_state(state)
}

async fn assets(uri: axum::http::Uri) -> axum::response::Response {
    use axum::{http::StatusCode, response::IntoResponse};

    if uri.path().starts_with("/api/") || uri.path().starts_with("/auth/") {
        return (StatusCode::NOT_FOUND, "Not found").into_response();
    }
    #[cfg(feature = "bundled-ui")]
    {
        #[derive(rust_embed::RustEmbed)]
        #[folder = "../web/dist/"]
        struct Assets;

        let path = uri.path().trim_start_matches('/');
        let path = if path.is_empty() { "index.html" } else { path };
        if let Some(asset) = Assets::get(path) {
            return (
                [(
                    header::CONTENT_TYPE,
                    mime_guess::from_path(path)
                        .first_or_octet_stream()
                        .to_string(),
                )],
                asset.data.into_owned(),
            )
                .into_response();
        }
    }
    (
        StatusCode::NOT_FOUND,
        "Web assets are not available. Use the Vite development server or package with bundled-ui.",
    )
        .into_response()
}

#[cfg(test)]
mod tests;
