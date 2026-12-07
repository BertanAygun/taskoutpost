use std::sync::Arc;

use axum::{
    body::Body,
    http::{Request, StatusCode},
    response::Response,
};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::{
    AppState, auth,
    clock::ManualClock,
    config::Config,
    models::{AccountStatus, Role},
    oidc::{Identity, Oidc},
    storage,
};

const VALID_DEFINITION: &str =
    r#"{"title":"Task","due_date":"2027-03-10","timezone":"UTC","recurrence":null}"#;

/// One global subscriber for the test binary, installed before any request runs.
/// Thread-scoped subscribers race with callsite registration in parallel tests.
fn test_logs() -> &'static Arc<crate::logs::LogBuffer> {
    use tracing_subscriber::{filter::Targets, fmt, prelude::*};

    static LOGS: std::sync::OnceLock<Arc<crate::logs::LogBuffer>> = std::sync::OnceLock::new();
    LOGS.get_or_init(|| {
        let logs = crate::logs::LogBuffer::new();
        let _ = tracing::subscriber::set_global_default(
            tracing_subscriber::registry().with(
                fmt::layer()
                    .with_ansi(false)
                    .with_writer(logs.writer())
                    .with_filter(Targets::new().with_target("taskoutpost", tracing::Level::DEBUG)),
            ),
        );
        logs
    })
}

struct TestApp {
    state: AppState,
    clock: Arc<ManualClock>,
    _directory: tempfile::TempDir,
}

impl TestApp {
    async fn native(&self, method: &str, path: &str, token: Option<&str>, body: Value) -> Response {
        self.native_with(method, path, token, body, &[]).await
    }

    async fn native_with(
        &self,
        method: &str,
        path: &str,
        token: Option<&str>,
        body: Value,
        headers: &[(&str, &str)],
    ) -> Response {
        let mut builder = Request::builder()
            .method(method)
            .uri(path)
            .header("content-type", "application/json");
        for (name, value) in headers {
            builder = builder.header(*name, *value);
        }
        if let Some(token) = token {
            builder = builder.header("authorization", format!("Bearer {token}"));
        }
        self.raw(
            builder
                .body(Body::from(body.to_string()))
                .expect("native request"),
        )
        .await
    }

    async fn new() -> Self {
        Self::open(tempfile::tempdir().expect("temporary database")).await
    }

    async fn open(directory: tempfile::TempDir) -> Self {
        test_logs();
        let config: Config = serde_json::from_value(json!({
            "bind": "127.0.0.1:0",
            "public_url": "https://tasks.example.test",
            "database_directory": directory.path(),
            "bootstrap_secret": "test-bootstrap-secret-at-least-32-bytes",
            "oidc": {
                "issuer": "https://id.example.test",
                "client_id": "test-client",
                "client_secret": "test-client-secret"
            }
        }))
        .expect("test config");
        config.validate().expect("valid config");
        let metadata = serde_json::from_value(json!({
            "issuer": "https://id.example.test/",
            "authorization_endpoint": "https://id.example.test/authorize",
            "token_endpoint": "https://id.example.test/token",
            "jwks_uri": "https://id.example.test/jwks",
            "response_types_supported": ["code"],
            "subject_types_supported": ["public"],
            "id_token_signing_alg_values_supported": ["RS256"],
            "jwks": { "keys": [] }
        }))
        .expect("provider metadata");
        let oidc = Oidc::from_metadata(&config, metadata, reqwest::Client::new())
            .expect("test OIDC client");
        let pool = storage::connect(&config).await.expect("migrate database");
        let clock = Arc::new(ManualClock::default());
        clock.set(Some("2027-03-10T12:00:00Z".parse().expect("instant")));
        Self {
            state: AppState {
                config: Arc::new(config),
                pool,
                oidc: Arc::new(oidc),
                clock: clock.clone(),
                logs: crate::logs::LogBuffer::new(),
            },
            clock,
            _directory: directory,
        }
    }
}

#[tokio::test]
async fn native_handoff_requires_explicit_browser_approval_and_single_use_verifier() {
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    use sha2::{Digest, Sha256};

    let app = TestApp::new().await;
    let admin = app.account("admin", true).await;
    let web = app.credentials(&admin).await;
    let verifier = auth::random_token();
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let started = app
        .native(
            "POST",
            "/api/v1/native/start",
            None,
            json!({"platform":"android","code_challenge": challenge}),
        )
        .await;
    assert_eq!(started.status(), StatusCode::CREATED);
    let started = body(started).await;
    let id = started["request_id"].as_str().expect("request ID");
    let redeem = json!({"request_id":id,"code_verifier":verifier});
    assert_eq!(
        app.native("POST", "/api/v1/native/token", None, redeem.clone())
            .await
            .status(),
        StatusCode::ACCEPTED
    );
    assert_eq!(
        app.native(
            "POST",
            "/api/v1/native/token",
            None,
            json!({"request_id":id,"code_verifier":auth::random_token()})
        )
        .await
        .status(),
        StatusCode::UNAUTHORIZED
    );
    let open = app
        .native("GET", &format!("/auth/native/{id}"), None, Value::Null)
        .await;
    assert_eq!(open.status(), StatusCode::SEE_OTHER);
    let native_cookie = open
        .headers()
        .get("set-cookie")
        .expect("flow cookie")
        .to_str()
        .expect("cookie text")
        .split(';')
        .next()
        .expect("cookie")
        .to_owned();
    let approve = || {
        Request::builder()
            .method("POST")
            .uri("/api/v1/native/request")
            .header("origin", "https://tasks.example.test")
            .header("x-csrf-token", &web.1)
            .header(
                "cookie",
                format!("__Host-taskoutpost_session={}; {native_cookie}", web.0),
            )
            .body(Body::empty())
            .expect("approve")
    };
    assert_eq!(app.raw(approve()).await.status(), StatusCode::NO_CONTENT);
    assert_eq!(app.raw(approve()).await.status(), StatusCode::BAD_REQUEST);
    let (a, b) = tokio::join!(
        app.native("POST", "/api/v1/native/token", None, redeem.clone()),
        app.native("POST", "/api/v1/native/token", None, redeem)
    );
    let credential = if a.status() == StatusCode::OK {
        assert_eq!(b.status(), StatusCode::UNAUTHORIZED);
        body(a).await
    } else {
        assert_eq!(a.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(b.status(), StatusCode::OK);
        body(b).await
    };
    let token = credential["token"].as_str().expect("native credential");
    let native_me = body(
        app.native("GET", "/api/v1/me", Some(token), Value::Null)
            .await,
    )
    .await;
    assert_eq!(native_me["user"]["id"], admin.id);
    assert_eq!(native_me["csrf_token"], "");
    app.set_timezone(&admin, "UTC").await;
    let response = app
        .native_with(
            "POST",
            "/api/v1/task-definitions",
            Some(token),
            json!({"title":"Native task","due_date":"2027-03-10","timezone":"UTC","recurrence":null}),
            &[("idempotency-key", &uuid::Uuid::new_v4().to_string())],
        )
        .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let task = body(response).await;
    assert_eq!(task["occurrence"]["title"], "Native task");
    let path = format!(
        "/api/v1/occurrences/{}/complete",
        task["occurrence"]["id"].as_str().expect("task ID")
    );
    let first = body(app.native("POST", &path, Some(token), Value::Null).await).await;
    assert_eq!(
        first,
        body(app.native("POST", &path, Some(token), Value::Null).await).await
    );
    assert_eq!(
        app.native("GET", "/api/v1/me", Some(&web.0), Value::Null)
            .await
            .status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        app.request(
            "GET",
            "/api/v1/me",
            Some(&(token.to_owned(), String::new())),
            Value::Null
        )
        .await
        .status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        app.native("POST", "/api/v1/native/request", Some(token), Value::Null)
            .await
            .status(),
        StatusCode::FORBIDDEN
    );
    let browser_bearer = Request::builder()
        .uri("/api/v1/me")
        .header("authorization", format!("Bearer {token}"))
        .header("origin", "https://tasks.example.test")
        .body(Body::empty())
        .expect("browser bearer");
    assert_eq!(
        app.raw(browser_bearer).await.status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        app.native("POST", "/auth/logout", Some(token), Value::Null)
            .await
            .status(),
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        app.native("GET", "/api/v1/me", Some(token), Value::Null)
            .await
            .status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        app.request("GET", "/api/v1/me", Some(&web), Value::Null)
            .await
            .status(),
        StatusCode::OK
    );
}

#[tokio::test]
async fn native_flows_expire_and_native_sessions_obey_permissions_and_revocation() {
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    use sha2::{Digest, Sha256};
    let app = TestApp::new().await;
    let admin = app.account("admin", true).await;
    let member = app.account("member", false).await;
    let admin_auth = app.credentials(&admin).await;
    let verifier = auth::random_token();
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let start = json!({"platform":"windows","code_challenge":challenge});
    assert_eq!(
        app.request("POST", "/api/v1/native/start", None, start.clone())
            .await
            .status(),
        StatusCode::FORBIDDEN
    );
    let started = body(
        app.native("POST", "/api/v1/native/start", None, start)
            .await,
    )
    .await;
    sqlx::query("UPDATE native_requests SET expires_at = 0")
        .execute(&app.state.pool)
        .await
        .expect("expire");
    assert_eq!(
        app.native(
            "POST",
            "/api/v1/native/token",
            None,
            json!({"request_id":started["request_id"],"code_verifier":verifier})
        )
        .await
        .status(),
        StatusCode::UNAUTHORIZED
    );
    let token = auth::random_token();
    sqlx::query("INSERT INTO sessions (token_hash,user_id,csrf_token,expires_at,kind) VALUES (?,?,'',?,'native')")
            .bind(auth::hash(&token)).bind(&member.id).bind(chrono::Utc::now().timestamp()+3600)
            .execute(&app.state.pool).await.expect("native session");
    assert_eq!(
        app.native(
            "GET",
            "/api/v1/occurrences?view=today",
            Some(&token),
            Value::Null
        )
        .await
        .status(),
        StatusCode::UNAUTHORIZED
    );
    let member_path = format!("/api/v1/users/{}", member.id);
    assert_eq!(
        app.request(
            "PATCH",
            &member_path,
            Some(&admin_auth),
            json!({"role":"member","status":"active"})
        )
        .await
        .status(),
        StatusCode::OK
    );
    assert_eq!(
        app.native("GET", "/api/v1/users", Some(&token), Value::Null)
            .await
            .status(),
        StatusCode::FORBIDDEN
    );
    app.set_timezone(&admin, "UTC").await;
    app.set_timezone(&member, "UTC").await;
    let task = app.add(&admin_auth, "Admin private task").await;
    assert_eq!(
        body(
            app.native(
                "GET",
                "/api/v1/occurrences?view=today",
                Some(&token),
                Value::Null
            )
            .await
        )
        .await["items"],
        json!([])
    );
    assert_eq!(
        app.native(
            "POST",
            &format!(
                "/api/v1/occurrences/{}/complete",
                task["occurrence"]["id"].as_str().expect("ID")
            ),
            Some(&token),
            Value::Null
        )
        .await
        .status(),
        StatusCode::NOT_FOUND
    );
    sqlx::query("UPDATE sessions SET expires_at=0 WHERE token_hash=?")
        .bind(auth::hash(&token))
        .execute(&app.state.pool)
        .await
        .expect("expire session");
    assert_eq!(
        app.native("GET", "/api/v1/me", Some(&token), Value::Null)
            .await
            .status(),
        StatusCode::UNAUTHORIZED
    );
    sqlx::query("UPDATE sessions SET expires_at=? WHERE token_hash=?")
        .bind(chrono::Utc::now().timestamp() + 3600)
        .bind(auth::hash(&token))
        .execute(&app.state.pool)
        .await
        .expect("restore expiry");
    assert_eq!(
        app.request(
            "PATCH",
            &member_path,
            Some(&admin_auth),
            json!({"role":"member","status":"disabled"})
        )
        .await
        .status(),
        StatusCode::OK
    );
    assert_eq!(
        app.native("GET", "/api/v1/me", Some(&token), Value::Null)
            .await
            .status(),
        StatusCode::UNAUTHORIZED
    );
}

impl TestApp {
    async fn account(&self, subject: &str, bootstrap: bool) -> crate::models::User {
        storage::register_identity(
            &self.state.pool,
            self.state.config.oidc.issuer.as_str(),
            identity(subject),
            bootstrap,
        )
        .await
        .expect("register identity")
    }

    async fn credentials(&self, user: &crate::models::User) -> (String, String) {
        let token = auth::random_token();
        let csrf = auth::random_token();
        sqlx::query("INSERT INTO sessions (token_hash, user_id, csrf_token, expires_at) VALUES (?, ?, ?, ?)")
            .bind(auth::hash(&token))
            .bind(&user.id)
            .bind(&csrf)
            .bind(chrono::Utc::now().timestamp() + 3600)
            .execute(&self.state.pool)
            .await
            .expect("seed session for API tests");
        (token, csrf)
    }

    async fn request(
        &self,
        method: &str,
        path: &str,
        credentials: Option<&(String, String)>,
        body: Value,
    ) -> Response {
        let mut builder = Request::builder()
            .method(method)
            .uri(path)
            .header("origin", "https://tasks.example.test")
            .header("content-type", "application/json");
        if let Some((token, csrf)) = credentials {
            builder = builder
                .header("cookie", format!("__Host-taskoutpost_session={token}"))
                .header("x-csrf-token", csrf);
        }
        self.raw(builder.body(Body::from(body.to_string())).expect("request"))
            .await
    }

    fn at(&self, instant: &str) {
        self.clock.set(Some(instant.parse().expect("instant")));
    }

    async fn set_timezone(&self, user: &crate::models::User, timezone: &str) {
        sqlx::query("UPDATE users SET timezone = ? WHERE id = ?")
            .bind(timezone)
            .bind(&user.id)
            .execute(&self.state.pool)
            .await
            .expect("set timezone");
    }

    async fn define_with_key(
        &self,
        (token, csrf): &(String, String),
        body: Value,
        key: &str,
    ) -> Response {
        let request = Request::builder()
            .method("POST")
            .uri("/api/v1/task-definitions")
            .header("origin", "https://tasks.example.test")
            .header("content-type", "application/json")
            .header("cookie", format!("__Host-taskoutpost_session={token}"))
            .header("x-csrf-token", csrf)
            .header("idempotency-key", key)
            .body(Body::from(body.to_string()))
            .expect("request");
        self.raw(request).await
    }

    async fn define(&self, credentials: &(String, String), body: Value) -> Response {
        self.define_with_key(credentials, body, &uuid::Uuid::new_v4().to_string())
            .await
    }

    async fn preview(&self, credentials: &(String, String), text: &str) -> Value {
        let response = self
            .request(
                "POST",
                "/api/v1/task-previews",
                Some(credentials),
                json!({"text":text}),
            )
            .await;
        assert_eq!(response.status(), StatusCode::OK, "preview {text}");
        body(response).await
    }

    /// Previews entry text and confirms it, as clients do.
    async fn add(&self, credentials: &(String, String), text: &str) -> Value {
        let preview = self.preview(credentials, text).await;
        let response = self
            .define(
                credentials,
                json!({
                    "title": preview["title"],
                    "due_date": preview["due_date"],
                    "timezone": preview["timezone"],
                    "recurrence": preview["recurrence"],
                    "tags": preview["tags"],
                }),
            )
            .await;
        assert_eq!(response.status(), StatusCode::CREATED, "create {text}");
        body(response).await
    }

    async fn view(&self, credentials: &(String, String), view: &str) -> Value {
        let response = self
            .request(
                "GET",
                &format!("/api/v1/occurrences?view={view}"),
                Some(credentials),
                Value::Null,
            )
            .await;
        assert_eq!(response.status(), StatusCode::OK, "view {view}");
        body(response).await
    }

    async fn get(&self, credentials: &(String, String), path: &str) -> Response {
        self.request("GET", path, Some(credentials), Value::Null)
            .await
    }

    /// Titles in a view filtered by tag.
    async fn tagged(&self, credentials: &(String, String), view: &str, tag: &str) -> Vec<String> {
        let response = self
            .get(
                credentials,
                &format!("/api/v1/occurrences?view={view}&tag={tag}"),
            )
            .await;
        assert_eq!(response.status(), StatusCode::OK, "view {view} tag {tag}");
        body(response).await["items"]
            .as_array()
            .expect("items")
            .iter()
            .map(|item| item["title"].as_str().expect("title").to_owned())
            .collect()
    }

    async fn complete(&self, credentials: &(String, String), id: &Value) -> Value {
        let path = format!("/api/v1/occurrences/{}/complete", id.as_str().expect("ID"));
        let response = self
            .request("POST", &path, Some(credentials), Value::Null)
            .await;
        assert_eq!(response.status(), StatusCode::OK, "complete {id}");
        body(response).await
    }

    async fn raw(&self, request: Request<Body>) -> Response {
        crate::router(self.state.clone())
            .oneshot(request)
            .await
            .expect("response")
    }
}

fn identity(subject: &str) -> Identity {
    Identity {
        subject: subject.into(),
        email: format!("{subject}@example.test"),
        display_name: subject.into(),
    }
}

async fn body(response: Response) -> Value {
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("body")
        .to_bytes();
    serde_json::from_slice(&bytes).expect("JSON")
}

#[tokio::test]
async fn bootstrap_is_atomic_and_survives_reopening_database() {
    let app = TestApp::new().await;
    let (a, b) = tokio::join!(app.account("alice", true), app.account("bob", true));
    let users = [a, b];
    assert_eq!(users.iter().filter(|u| u.role == Role::Admin).count(), 1);
    assert_eq!(
        users
            .iter()
            .filter(|u| u.status == AccountStatus::Pending)
            .count(),
        1
    );
    let reopened = storage::connect(&app.state.config).await.expect("reopen");
    let initialized: bool = sqlx::query_scalar("SELECT bootstrapped FROM app_state")
        .fetch_one(&reopened)
        .await
        .expect("state");
    assert!(initialized);
    let user = app.account("later", true).await;
    assert_eq!(user.role, Role::Member);
    assert_eq!(user.status, AccountStatus::Pending);
}

#[tokio::test]
async fn task_history_is_private_persistent_and_completion_is_idempotent() {
    let app = TestApp::new().await;
    let admin = app.account("admin", true).await;
    let member = app.account("member", false).await;
    sqlx::query("UPDATE users SET status = 'active' WHERE id = ?")
        .bind(&member.id)
        .execute(&app.state.pool)
        .await
        .expect("activate");
    app.set_timezone(&admin, "UTC").await;
    app.set_timezone(&member, "UTC").await;
    let admin_auth = app.credentials(&admin).await;
    let member_auth = app.credentials(&member).await;
    let created = app.add(&admin_auth, "  First task  ").await;
    let task = &created["occurrence"];
    assert_eq!(task["title"], "First task");
    assert_eq!(task["due_date"], "2027-03-10");
    assert_eq!(task["status"], "pending");
    assert!(task["completed_at"].is_null());
    assert!(task["recurrence"].is_null());
    assert!(task["created_at"].as_str().expect("date").ends_with('Z'));
    let id = task["id"].as_str().expect("id");
    assert_eq!(app.view(&member_auth, "today").await["items"], json!([]));
    assert_eq!(app.view(&member_auth, "history").await["items"], json!([]));
    let occurrence = format!("/api/v1/occurrences/{id}");
    let complete = format!("{occurrence}/complete");
    for path in [&occurrence, &complete] {
        let method = if path == &complete { "POST" } else { "GET" };
        let response = app
            .request(method, path, Some(&member_auth), Value::Null)
            .await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        assert_eq!(body(response).await["code"], "not_found");
    }
    let first = body(
        app.request("POST", &complete, Some(&admin_auth), Value::Null)
            .await,
    )
    .await;
    app.at("2027-03-10T13:00:00Z");
    let second = body(
        app.request("POST", &complete, Some(&admin_auth), Value::Null)
            .await,
    )
    .await;
    assert_eq!(first, second);
    assert_eq!(first["occurrence"]["status"], "completed");
    assert_eq!(
        first["occurrence"]["completed_at"],
        "2027-03-10T12:00:00.000Z"
    );
    assert_eq!(first["occurrence"]["closure_reason"], "completed");
    assert!(first["next_occurrence"].is_null());
    assert!(first["next_due_date"].is_null());
    let history = app.view(&admin_auth, "history").await;
    assert_eq!(history["items"][0]["id"], id);
    assert_eq!(app.view(&admin_auth, "today").await["items"], json!([]));
    let pool = storage::connect(&app.state.config)
        .await
        .expect("reopen database");
    let stored: (Option<String>, Option<String>) = sqlx::query_as(
        "SELECT completed_at, completed_local_date FROM task_occurrences WHERE id = ?",
    )
    .bind(id)
    .fetch_one(&pool)
    .await
    .expect("persisted occurrence");
    assert_eq!(stored.0.as_deref(), Some("2027-03-10T12:00:00.000Z"));
    assert_eq!(stored.1.as_deref(), Some("2027-03-10"));
}

#[tokio::test]
async fn previews_and_creation_require_a_confirmed_timezone_and_idempotency_key() {
    let app = TestApp::new().await;
    let admin = app.account("admin", true).await;
    let auth = app.credentials(&admin).await;
    // 02:00 UTC is still the previous evening in New York.
    app.at("2027-03-10T02:00:00Z");
    let response = app
        .request(
            "POST",
            "/api/v1/task-previews",
            Some(&auth),
            json!({"text":"Read"}),
        )
        .await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    assert_eq!(body(response).await["code"], "timezone_required");
    let today = app.view(&auth, "today").await;
    assert_eq!(today["items"], json!([]));
    assert!(today["today"].is_null() && today["timezone"].is_null());
    let response = app
        .request(
            "PATCH",
            "/api/v1/me",
            Some(&auth),
            json!({"timezone":"Mars/Base"}),
        )
        .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(body(response).await["code"], "invalid_timezone");
    let user = body(
        app.request(
            "PATCH",
            "/api/v1/me",
            Some(&auth),
            json!({"timezone":"America/New_York"}),
        )
        .await,
    )
    .await;
    assert_eq!(user["timezone"], "America/New_York");
    assert_eq!(user["display_name"], "admin");

    let fixed = app.preview(&auth, "Clean downstairs every 3 days").await;
    assert_eq!(fixed["title"], "Clean downstairs");
    assert_eq!(fixed["today"], "2027-03-09");
    assert_eq!(fixed["due_date"], "2027-03-09");
    assert_eq!(fixed["warnings"], json!(["due_date_defaulted_to_today"]));
    assert_eq!(
        fixed["recurrence"],
        json!({"mode":"fixed","interval":{"count":3,"unit":"day"}})
    );
    let dates: Vec<&str> = fixed["dates"]
        .as_array()
        .expect("dates")
        .iter()
        .map(|date| {
            assert_eq!(date["conditional"], false);
            date["date"].as_str().expect("date")
        })
        .collect();
    assert_eq!(
        dates,
        [
            "2027-03-09",
            "2027-03-12",
            "2027-03-15",
            "2027-03-18",
            "2027-03-21"
        ]
    );
    let relative = app
        .preview(&auth, "Water plants every! 2 weeks tomorrow")
        .await;
    assert_eq!(relative["due_date"], "2027-03-10");
    assert_eq!(relative["warnings"], json!([]));
    assert_eq!(
        relative["dates"][0],
        json!({"date":"2027-03-10","conditional":false})
    );
    assert_eq!(
        relative["dates"][1],
        json!({"date":"2027-03-24","conditional":true})
    );
    for (text, code) in [
        ("Clean every other day", "unsupported_schedule"),
        ("Pay bills 2027-03-08", "due_date_in_past"),
        ("Pay bills 2027-02-30", "invalid_date"),
        ("Clean every 1001 days", "invalid_interval"),
    ] {
        let response = app
            .request(
                "POST",
                "/api/v1/task-previews",
                Some(&auth),
                json!({"text":text}),
            )
            .await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{text}");
        assert_eq!(body(response).await["code"], code, "{text}");
    }

    let request = json!({
        "title": fixed["title"],
        "due_date": fixed["due_date"],
        "timezone": fixed["timezone"],
        "recurrence": fixed["recurrence"],
    });
    let response = app
        .request(
            "POST",
            "/api/v1/task-definitions",
            Some(&auth),
            request.clone(),
        )
        .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(body(response).await["code"], "idempotency_key_required");
    let mut changed_zone = request.clone();
    changed_zone["timezone"] = json!("UTC");
    let response = app.define(&auth, changed_zone).await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    assert_eq!(body(response).await["code"], "timezone_changed");
    let mut invalid_interval = request.clone();
    invalid_interval["recurrence"]["interval"]["count"] = json!(0);
    let response = app.define(&auth, invalid_interval).await;
    assert_eq!(body(response).await["code"], "invalid_interval");

    let key = uuid::Uuid::new_v4().to_string();
    let response = app.define_with_key(&auth, request.clone(), &key).await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let created = body(response).await;
    assert_eq!(created["definition"]["recurrence"], fixed["recurrence"]);
    assert_eq!(created["definition"]["timezone"], "America/New_York");
    assert_eq!(created["occurrence"]["due_date"], "2027-03-09");
    let replay = body(app.define_with_key(&auth, request.clone(), &key).await).await;
    assert_eq!(replay, created);
    let mut different = request;
    different["title"] = json!("Something else");
    let response = app.define_with_key(&auth, different, &key).await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    assert_eq!(body(response).await["code"], "idempotency_conflict");
    let definitions: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM task_definitions")
        .fetch_one(&app.state.pool)
        .await
        .expect("count");
    assert_eq!(definitions, 1);
    app.add(&auth, "Water plants every! 2 weeks tomorrow").await;
    let today = app.view(&auth, "today").await;
    assert_eq!(today["today"], "2027-03-09");
    assert_eq!(today["timezone"], "America/New_York");
    assert_eq!(today["items"][0]["title"], "Clean downstairs");
    assert_eq!(
        app.view(&auth, "upcoming").await["items"][0]["title"],
        "Water plants"
    );
}

#[tokio::test]
async fn fixed_schedules_close_missed_occurrences_and_catch_up_in_batches() {
    let app = TestApp::new().await;
    let admin = app.account("admin", true).await;
    app.set_timezone(&admin, "UTC").await;
    let auth = app.credentials(&admin).await;
    app.at("2027-01-31T10:00:00Z");
    let rent = app.add(&auth, "Pay rent every month").await;
    let first = rent["occurrence"]["id"].as_str().expect("ID").to_owned();
    app.at("2027-02-27T23:59:59Z");
    let overdue = app.view(&auth, "overdue").await;
    assert_eq!(overdue["items"][0]["id"], first.as_str());
    assert_eq!(app.view(&auth, "today").await["items"], json!([]));

    app.at("2027-02-28T00:30:00Z");
    let today = app.view(&auth, "today").await;
    assert_eq!(today["items"][0]["due_date"], "2027-02-28");
    assert_eq!(app.view(&auth, "overdue").await["items"], json!([]));
    let missed = &app.view(&auth, "history").await["items"][0];
    assert_eq!(missed["id"], first.as_str());
    assert_eq!(missed["status"], "not_done");
    assert_eq!(missed["closure_reason"], "superseded");
    assert_eq!(missed["closed_at"], "2027-02-28T00:00:00.000Z");
    let response = app
        .request(
            "POST",
            &format!("/api/v1/occurrences/{first}/complete"),
            Some(&auth),
            Value::Null,
        )
        .await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    assert_eq!(body(response).await["code"], "occurrence_closed");
    let completion = app.complete(&auth, &today["items"][0]["id"]).await;
    assert_eq!(completion["occurrence"]["status"], "completed");
    assert!(completion["next_occurrence"].is_null());
    assert_eq!(completion["next_due_date"], "2027-03-31");

    app.at("2027-03-31T00:00:00Z");
    let today = app.view(&auth, "today").await;
    assert_eq!(today["items"][0]["due_date"], "2027-03-31");
    let history = app.view(&auth, "history").await;
    let statuses: Vec<&str> = history["items"]
        .as_array()
        .expect("history")
        .iter()
        .map(|item| item["status"].as_str().expect("status"))
        .collect();
    assert_eq!(statuses, ["completed", "not_done"]);

    let daily = app.add(&auth, "Stretch every day").await;
    let definition = daily["definition"]["id"].as_str().expect("ID").to_owned();
    // 642 days later needs more than one request's 500 transitions.
    app.at("2029-01-01T12:00:00Z");
    let response = app
        .request(
            "GET",
            "/api/v1/occurrences?view=today",
            Some(&auth),
            Value::Null,
        )
        .await;
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(response.headers()["retry-after"], "1");
    assert_eq!(body(response).await["code"], "schedule_catch_up");
    let today = app.view(&auth, "today").await;
    assert_eq!(today["items"].as_array().expect("items").len(), 1);
    assert_eq!(today["items"][0]["definition_id"], definition.as_str());
    let (total, pending, dates, missed): (i64, i64, i64, i64) = sqlx::query_as(
        "SELECT COUNT(*), SUM(status = 'pending'), COUNT(DISTINCT due_date), \
         SUM(status = 'not_done' AND superseded_by_id IS NOT NULL) \
         FROM task_occurrences WHERE definition_id = ?",
    )
    .bind(&definition)
    .fetch_one(&app.state.pool)
    .await
    .expect("counts");
    assert_eq!((total, pending, dates, missed), (643, 1, 643, 642));
}

#[tokio::test]
async fn completion_relative_schedules_wait_for_completion() {
    let app = TestApp::new().await;
    let admin = app.account("admin", true).await;
    app.set_timezone(&admin, "Europe/Istanbul").await;
    let auth = app.credentials(&admin).await;
    app.at("2027-01-31T08:00:00Z");
    let created = app.add(&auth, "Water plants every! month").await;
    let first = &created["occurrence"]["id"];
    app.at("2027-03-15T08:00:00Z");
    let overdue = app.view(&auth, "overdue").await;
    assert_eq!(overdue["items"].as_array().expect("items").len(), 1);
    assert_eq!(overdue["items"][0]["id"], *first);
    assert_eq!(
        overdue["items"][0]["recurrence"],
        json!({"mode":"after_completion","interval":{"count":1,"unit":"month"}})
    );
    // 22:30 UTC is already the next day in Istanbul.
    app.at("2027-03-15T22:30:00Z");
    let completion = app.complete(&auth, first).await;
    let next = &completion["next_occurrence"];
    assert_eq!(next["due_date"], "2027-04-16");
    assert_eq!(next["status"], "pending");
    assert_eq!(completion["next_due_date"], "2027-04-16");
    let replay = app.complete(&auth, first).await;
    assert_eq!(replay["next_occurrence"]["id"], next["id"]);
    let response = app
        .request(
            "POST",
            &format!(
                "/api/v1/occurrences/{}/complete",
                next["id"].as_str().expect("ID")
            ),
            Some(&auth),
            Value::Null,
        )
        .await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    assert_eq!(body(response).await["code"], "not_active");
    let (count, local): (i64, Option<String>) = sqlx::query_as(
        "SELECT COUNT(*), MAX(completed_local_date) FROM task_occurrences WHERE definition_id = ?",
    )
    .bind(created["definition"]["id"].as_str())
    .fetch_one(&app.state.pool)
    .await
    .expect("counts");
    assert_eq!((count, local.as_deref()), (2, Some("2027-03-16")));
    assert_eq!(
        app.view(&auth, "upcoming").await["items"][0]["id"],
        next["id"]
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_completions_create_one_successor_and_cannot_revive_closed_work() {
    let app = TestApp::new().await;
    let admin = app.account("admin", true).await;
    app.set_timezone(&admin, "UTC").await;
    let auth = app.credentials(&admin).await;
    app.at("2027-03-10T12:00:00Z");
    let relative = app.add(&auth, "Water plants every! 2 days").await;
    let fixed = app.add(&auth, "Stretch every day").await;
    let attempt = |id: &Value| {
        let path = format!("/api/v1/occurrences/{}/complete", id.as_str().expect("ID"));
        let app = &app;
        let auth = &auth;
        async move {
            let response = app.request("POST", &path, Some(auth), Value::Null).await;
            (response.status(), body(response).await)
        }
    };

    let first = &relative["occurrence"]["id"];
    let results = tokio::join!(
        attempt(first),
        attempt(first),
        attempt(first),
        attempt(first),
        attempt(first)
    );
    let results = [results.0, results.1, results.2, results.3, results.4];
    let successor = &results[0].1["next_occurrence"]["id"];
    for (status, result) in &results {
        assert_eq!(*status, StatusCode::OK);
        assert_eq!(result["next_occurrence"]["id"], *successor);
    }
    let (count,): (i64,) =
        sqlx::query_as("SELECT COUNT(*) FROM task_occurrences WHERE definition_id = ?")
            .bind(relative["definition"]["id"].as_str())
            .fetch_one(&app.state.pool)
            .await
            .expect("count");
    assert_eq!(count, 2);

    // At the next fixed date, completion and reconciliation race; exactly one wins.
    app.at("2027-03-11T00:00:00Z");
    let missed = &fixed["occurrence"]["id"];
    let (completed, listed) = tokio::join!(attempt(missed), app.view(&auth, "history"));
    let (status, result) = completed;
    let (final_status,): (String,) =
        sqlx::query_as("SELECT status FROM task_occurrences WHERE id = ?")
            .bind(missed.as_str())
            .fetch_one(&app.state.pool)
            .await
            .expect("status");
    if status == StatusCode::OK {
        assert_eq!(result["occurrence"]["status"], "completed");
        assert_eq!(final_status, "completed");
    } else {
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(result["code"], "occurrence_closed");
        assert_eq!(final_status, "not_done");
    }
    let history = listed["items"].as_array().expect("history");
    assert!(
        history
            .iter()
            .all(|item| item["id"] != *missed || item["status"] == final_status.as_str())
    );
    let (pending,): (i64,) = sqlx::query_as(
        "SELECT COUNT(*) FROM task_occurrences WHERE definition_id = ? AND status = 'pending'",
    )
    .bind(fixed["definition"]["id"].as_str())
    .fetch_one(&app.state.pool)
    .await
    .expect("pending");
    assert_eq!(pending, 1);
}

#[tokio::test]
async fn tags_are_parsed_snapshotted_filtered_and_private() {
    let app = TestApp::new().await;
    let admin = app.account("admin", true).await;
    let member = app.account("member", false).await;
    sqlx::query("UPDATE users SET status = 'active' WHERE id = ?")
        .bind(&member.id)
        .execute(&app.state.pool)
        .await
        .expect("activate");
    app.set_timezone(&admin, "UTC").await;
    app.set_timezone(&member, "UTC").await;
    let auth = app.credentials(&admin).await;
    let member_auth = app.credentials(&member).await;

    let preview = app
        .preview(&auth, "Water plant every day #home #Garden #home")
        .await;
    assert_eq!(preview["title"], "Water plant");
    assert_eq!(preview["tags"], json!(["garden", "home"]));
    let response = app
        .request(
            "POST",
            "/api/v1/task-previews",
            Some(&auth),
            json!({"text":"Clean #home,"}),
        )
        .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(body(response).await["code"], "invalid_tag");

    let water = app.add(&auth, "Water plant every day #home #Garden").await;
    assert_eq!(water["definition"]["tags"], json!(["garden", "home"]));
    assert_eq!(water["occurrence"]["tags"], json!(["garden", "home"]));
    let call = app.add(&auth, "Call mom every! 2 days #family").await;
    app.add(&auth, "Pay invoice #42 tomorrow #home").await;
    app.add(&auth, "Untagged").await;
    app.add(&member_auth, "Member chore #home").await;

    assert_eq!(app.tagged(&auth, "today", "home").await, ["Water plant"]);
    assert_eq!(app.tagged(&auth, "today", "HOME").await, ["Water plant"]);
    assert_eq!(
        app.tagged(&auth, "upcoming", "home").await,
        ["Pay invoice #42"]
    );
    assert_eq!(app.tagged(&auth, "today", "family").await, ["Call mom"]);
    assert!(app.tagged(&auth, "today", "unknown").await.is_empty());
    assert_eq!(
        app.view(&auth, "today").await["items"]
            .as_array()
            .expect("items")
            .len(),
        3
    );
    assert_eq!(
        app.tagged(&member_auth, "today", "home").await,
        ["Member chore"]
    );
    assert!(app.tagged(&member_auth, "today", "family").await.is_empty());
    let response = app
        .get(&auth, "/api/v1/occurrences?view=today&tag=bad!")
        .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(body(response).await["code"], "invalid_tag");

    let list = body(app.get(&auth, "/api/v1/tags").await).await;
    assert_eq!(
        list,
        json!({"items":[
            {"name":"family","pending":1},
            {"name":"garden","pending":1},
            {"name":"home","pending":2}
        ]})
    );
    let list = body(app.get(&member_auth, "/api/v1/tags").await).await;
    assert_eq!(list, json!({"items":[{"name":"home","pending":1}]}));

    // Fixed transitions and completion-relative successors inherit tags.
    app.at("2027-03-11T12:00:00Z");
    let today = app.view(&auth, "today").await;
    let next_water = today["items"]
        .as_array()
        .expect("items")
        .iter()
        .find(|item| item["title"] == "Water plant")
        .expect("next water occurrence");
    assert_eq!(next_water["tags"], json!(["garden", "home"]));
    assert_eq!(
        app.tagged(&auth, "history", "garden").await,
        ["Water plant"]
    );
    let completion = app.complete(&auth, &call["occurrence"]["id"]).await;
    assert_eq!(completion["occurrence"]["tags"], json!(["family"]));
    assert_eq!(completion["next_occurrence"]["tags"], json!(["family"]));
    assert_eq!(app.tagged(&auth, "upcoming", "family").await, ["Call mom"]);

    // Occurrences keep their snapshot when the definition's tags change.
    sqlx::query("DELETE FROM task_definition_tags WHERE definition_id = ?")
        .bind(water["definition"]["id"].as_str())
        .execute(&app.state.pool)
        .await
        .expect("remove definition tags");
    app.at("2027-03-12T12:00:00Z");
    assert!(app.tagged(&auth, "today", "home").await.is_empty());
    assert_eq!(
        app.tagged(&auth, "overdue", "home").await,
        ["Pay invoice #42"]
    );
    assert_eq!(app.tagged(&auth, "history", "garden").await.len(), 2);
    let list = body(app.get(&auth, "/api/v1/tags").await).await;
    assert_eq!(list["items"][1], json!({"name":"garden","pending":0}));

    // Direct creation validates, normalizes, and hashes tags.
    let request = json!({
        "title": "Plan week",
        "due_date": "2027-03-12",
        "timezone": "UTC",
        "recurrence": null,
        "tags": ["Work", "work", "planning"],
    });
    let key = uuid::Uuid::new_v4().to_string();
    let created = body(app.define_with_key(&auth, request.clone(), &key).await).await;
    assert_eq!(created["definition"]["tags"], json!(["planning", "work"]));
    assert_eq!(created["occurrence"]["tags"], json!(["planning", "work"]));
    let replay = body(app.define_with_key(&auth, request.clone(), &key).await).await;
    assert_eq!(replay, created);
    let mut different = request.clone();
    different["tags"] = json!(["work"]);
    let response = app.define_with_key(&auth, different, &key).await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    assert_eq!(body(response).await["code"], "idempotency_conflict");
    for (tags, code) in [
        (json!(["bad tag"]), "invalid_tag"),
        (json!(["#home"]), "invalid_tag"),
        (
            json!((0..11).map(|n| format!("t{n}")).collect::<Vec<_>>()),
            "too_many_tags",
        ),
    ] {
        let mut invalid = request.clone();
        invalid["tags"] = tags;
        let response = app.define(&auth, invalid).await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        assert_eq!(body(response).await["code"], code);
    }
    let (tags, admin_home): (i64, i64) =
        sqlx::query_as("SELECT COUNT(*), SUM(owner_id = ? AND name = 'home') FROM tags")
            .bind(&admin.id)
            .fetch_one(&app.state.pool)
            .await
            .expect("tag rows");
    assert_eq!((tags, admin_home), (6, 1));
    let violations: Vec<(String,)> = sqlx::query_as("PRAGMA foreign_key_check")
        .fetch_all(&app.state.pool)
        .await
        .expect("foreign keys");
    assert!(violations.is_empty());
}

/// A database migrated only through `last_version`, as an older release left it.
async fn database_at_version(last_version: i64) -> (tempfile::TempDir, sqlx::SqlitePool) {
    let directory = tempfile::tempdir().expect("temporary database");
    let options = sqlx::sqlite::SqliteConnectOptions::new()
        .filename(directory.path().join("taskoutpost.db"))
        .create_if_missing(true)
        .foreign_keys(true);
    let pool = sqlx::SqlitePool::connect_with(options)
        .await
        .expect("older database");
    let mut migrator = storage::migrator();
    migrator.migrations = migrator
        .migrations
        .iter()
        .filter(|migration| migration.version <= last_version)
        .cloned()
        .collect::<Vec<_>>()
        .into();
    migrator.run(&pool).await.expect("older schema");
    (directory, pool)
}

// Data compatibility (ADR 15): every released schema upgrades to the current one.
// Each new migration must extend this test with data written by older schemas.
#[tokio::test]
async fn upgrade_from_every_released_schema_preserves_data() {
    for last_version in [1, 2] {
        upgrade_preserves_v0_1_data(last_version).await;
    }
    upgrade_preserves_scheduled_data(3).await;
}

async fn upgrade_preserves_scheduled_data(last_version: i64) {
    let (directory, pool) = database_at_version(last_version).await;
    for statement in [
        "INSERT INTO users (id, issuer, subject, display_name, email, role, status, created_at, \
         timezone) VALUES ('u1', 'https://id.example.test/', 'sched', 'Sched', 's@example.test', \
         'admin', 'active', '2027-03-01T00:00:00.000Z', 'UTC')",
        "INSERT INTO task_definitions (id, owner_id, title, created_at) \
         VALUES ('d1', 'u1', 'Daily', '2027-03-09T08:00:00.000Z')",
        "INSERT INTO schedule_revisions (id, definition_id, owner_id, effective_from, mode, \
         anchor_date, timezone, interval_count, interval_unit, created_at) VALUES ('r1', 'd1', \
         'u1', '2027-03-09', 'fixed', '2027-03-09', 'UTC', 1, 'day', '2027-03-09T08:00:00.000Z')",
        "INSERT INTO task_occurrences (id, definition_id, revision_id, owner_id, title_snapshot, \
         due_date, status, created_at) VALUES ('o1', 'd1', 'r1', 'u1', 'Daily', '2027-03-09', \
         'pending', '2027-03-09T08:00:00.000Z')",
    ] {
        sqlx::query(statement)
            .execute(&pool)
            .await
            .expect("scheduled data");
    }
    pool.close().await;
    let app = TestApp::open(directory).await;
    let user: crate::models::User = sqlx::query_as("SELECT * FROM users WHERE id = 'u1'")
        .fetch_one(&app.state.pool)
        .await
        .expect("user");
    let auth = app.credentials(&user).await;
    let today = app.view(&auth, "today").await;
    assert_eq!(today["items"][0]["due_date"], "2027-03-10");
    assert_eq!(today["items"][0]["tags"], json!([]));
    let missed = &app.view(&auth, "history").await["items"][0];
    assert_eq!(missed["id"], "o1");
    assert_eq!(missed["status"], "not_done");
    assert_eq!(missed["tags"], json!([]));
    let created = app.add(&auth, "Tagged after upgrade #home").await;
    assert_eq!(created["occurrence"]["tags"], json!(["home"]));
    let violations: Vec<(String,)> = sqlx::query_as("PRAGMA foreign_key_check")
        .fetch_all(&app.state.pool)
        .await
        .expect("foreign keys");
    assert!(violations.is_empty());
}

async fn upgrade_preserves_v0_1_data(last_version: i64) {
    let (directory, pool) = database_at_version(last_version).await;
    {
        sqlx::query(
            "INSERT INTO users (id, issuer, subject, display_name, email, role, status, created_at) \
             VALUES ('u1', 'https://id.example.test/', 'legacy', 'Legacy', 'l@example.test', \
             'admin', 'active', '2026-01-01T00:00:00.000Z')",
        )
        .execute(&pool)
        .await
        .expect("user");
        sqlx::query(
            "INSERT INTO tasks (id, owner_id, title, created_at, completed_at) VALUES \
             ('11111111-1111-4111-8111-111111111111', 'u1', 'Open task', '2026-01-02T00:00:00.000Z', NULL), \
             ('22222222-2222-4222-8222-222222222222', 'u1', 'Done task', '2026-01-03T00:00:00.000Z', '2026-01-04T00:00:00.000Z')",
        )
        .execute(&pool)
        .await
        .expect("tasks");
        sqlx::query(
            "INSERT INTO sessions (token_hash, user_id, csrf_token, expires_at) \
             VALUES ('legacy-session', 'u1', 'csrf', 4102444800)",
        )
        .execute(&pool)
        .await
        .expect("session");
        pool.close().await;
    }
    let app = TestApp::open(directory).await;
    let kind: String =
        sqlx::query_scalar("SELECT kind FROM sessions WHERE token_hash = 'legacy-session'")
            .fetch_one(&app.state.pool)
            .await
            .expect("session survives");
    assert_eq!(kind, "web");
    let user: crate::models::User = sqlx::query_as("SELECT * FROM users WHERE id = 'u1'")
        .fetch_one(&app.state.pool)
        .await
        .expect("user");
    assert!(user.timezone.is_none());
    // Every pooled connection must describe the upgraded schema, not a stale one.
    let mut connections = Vec::new();
    for _ in 0..5 {
        let mut connection = app.state.pool.acquire().await.expect("connection");
        let current: crate::models::User = sqlx::query_as("SELECT * FROM users WHERE id = 'u1'")
            .fetch_one(&mut *connection)
            .await
            .expect("user on every connection");
        assert_eq!(current.id, user.id);
        connections.push(connection);
    }
    drop(connections);
    let auth = app.credentials(&user).await;
    let undated = app.view(&auth, "undated").await;
    assert_eq!(undated["items"].as_array().expect("items").len(), 1);
    let open = &undated["items"][0];
    assert_eq!(open["id"], "11111111-1111-4111-8111-111111111111");
    assert_eq!(open["title"], "Open task");
    assert_eq!(open["created_at"], "2026-01-02T00:00:00.000Z");
    assert!(open["due_date"].is_null() && open["recurrence"].is_null());
    let history = app.view(&auth, "history").await;
    assert_eq!(
        history["items"][0]["id"],
        "22222222-2222-4222-8222-222222222222"
    );
    assert_eq!(
        history["items"][0]["completed_at"],
        "2026-01-04T00:00:00.000Z"
    );
    assert_eq!(history["items"][0]["closed_at"], "2026-01-04T00:00:00.000Z");
    assert_eq!(app.view(&auth, "today").await["items"], json!([]));
    let done = app.complete(&auth, &open["id"]).await;
    assert_eq!(done["occurrence"]["status"], "completed");
    assert!(done["next_occurrence"].is_null());
    let (definitions, distinct, tables): (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT COUNT(*) FROM task_definitions), \
         (SELECT COUNT(DISTINCT definition_id) FROM task_occurrences), \
         (SELECT COUNT(*) FROM sqlite_master WHERE name = 'tasks')",
    )
    .fetch_one(&app.state.pool)
    .await
    .expect("counts");
    assert_eq!((definitions, distinct, tables), (2, 2, 0));
    let violations: Vec<(String,)> = sqlx::query_as("PRAGMA foreign_key_check")
        .fetch_all(&app.state.pool)
        .await
        .expect("foreign keys");
    assert!(violations.is_empty());
}

#[tokio::test]
async fn migrations_accept_checksums_recorded_from_crlf_checkouts() {
    let (directory, pool) = database_at_version(i64::MAX).await;
    let first = storage::migrator()
        .iter()
        .next()
        .cloned()
        .expect("first migration");
    let crlf = sqlx::migrate::Migration::new(
        first.version,
        first.description.clone(),
        first.migration_type,
        std::borrow::Cow::Owned(first.sql.replace('\n', "\r\n")),
        first.no_tx,
    );
    sqlx::query("UPDATE _sqlx_migrations SET checksum = ? WHERE version = ?")
        .bind(crlf.checksum.as_ref())
        .bind(first.version)
        .execute(&pool)
        .await
        .expect("record CRLF checksum");
    pool.close().await;
    let app = TestApp::open(directory).await;
    let recorded: Vec<u8> =
        sqlx::query_scalar("SELECT checksum FROM _sqlx_migrations WHERE version = ?")
            .bind(first.version)
            .fetch_one(&app.state.pool)
            .await
            .expect("checksum");
    assert_eq!(recorded, first.checksum.as_ref());
}

/// SHA-384 of each released migration with LF line endings. Released migrations
/// must never change (ADR 15); add a pin when adding a migration.
const RELEASED_MIGRATIONS: &[(i64, &str)] = &[
    (
        1,
        "389c5493ffea39040fc01f514cdeeaf01a1c39c3ae605d0ff950e2bc6c26a8d663546ff14936d8e2f2cf63e8e663e6f0",
    ),
    (
        2,
        "fe7fd7a2284cfb4e6960fb7c4cc06bdd6e2b746d1200965adb7de7cd30ded00074c60d99cb18f4235a45fc81fb6fa916",
    ),
    (
        3,
        "fd70479c055496f5157b6cda02a9f12a7e87f5b1f768092cadaf7921520f5eabb0cafcbce0d430b248c8f973ed0c215d",
    ),
    (
        4,
        "f26295e15719b71972b9b229709d3808994490d06aa86e382b46371af6fed4eeaee784ab4c043cb6cb0eafd0fb7b8fa7",
    ),
];

#[test]
fn released_migrations_are_never_edited() {
    let migrator = storage::migrator();
    let actual: Vec<(i64, String)> = migrator
        .iter()
        .map(|migration| {
            let hex = migration
                .checksum
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>();
            (migration.version, hex)
        })
        .collect();
    for (version, hex) in &actual {
        match RELEASED_MIGRATIONS
            .iter()
            .find(|(pinned, _)| pinned == version)
        {
            Some((_, pinned)) => assert_eq!(
                hex, pinned,
                "migration {version} changed after release; add a new migration instead"
            ),
            None => panic!("migration {version} is not pinned in RELEASED_MIGRATIONS: {hex}"),
        }
    }
    assert_eq!(
        actual.len(),
        RELEASED_MIGRATIONS.len(),
        "a released migration was removed"
    );
}

#[tokio::test]
async fn mutations_require_origin_csrf_and_valid_input() {
    let app = TestApp::new().await;
    let admin = app.account("admin", true).await;
    let credentials = app.credentials(&admin).await;
    app.set_timezone(&admin, "UTC").await;
    assert_eq!(
        app.request(
            "GET",
            "/api/v1/occurrences?view=later",
            Some(&credentials),
            Value::Null
        )
        .await
        .status(),
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        app.request("GET", "/api/v1/occurrences?view=today", None, Value::Null)
            .await
            .status(),
        StatusCode::UNAUTHORIZED
    );
    for title in [
        "".to_owned(),
        "   ".to_owned(),
        "x".repeat(501),
        "line\nbreak".to_owned(),
    ] {
        assert_eq!(
            app.define(
                &credentials,
                json!({"title":title,"due_date":"2027-03-10","timezone":"UTC","recurrence":null})
            )
            .await
            .status(),
            StatusCode::BAD_REQUEST
        );
    }
    for (origin, csrf) in [
        ("https://evil.example", credentials.1.as_str()),
        ("https://tasks.example.test", "wrong"),
    ] {
        let request = Request::builder()
            .method("POST")
            .uri("/api/v1/task-definitions")
            .header("origin", origin)
            .header("x-csrf-token", csrf)
            .header(
                "cookie",
                format!("__Host-taskoutpost_session={}", credentials.0),
            )
            .header("content-type", "application/json")
            .body(Body::from(VALID_DEFINITION))
            .expect("request");
        assert_eq!(app.raw(request).await.status(), StatusCode::FORBIDDEN);
    }
    let request = Request::builder()
        .method("POST")
        .uri("/api/v1/task-definitions")
        .header(
            "cookie",
            format!("__Host-taskoutpost_session={}", credentials.0),
        )
        .header("content-type", "application/json")
        .body(Body::from(VALID_DEFINITION))
        .expect("request");
    assert_eq!(app.raw(request).await.status(), StatusCode::FORBIDDEN);
    assert_eq!(
        app.define(
            &credentials,
            json!({"title":"Task","due_date":"2027-03-10","timezone":"UTC","recurrence":null,"labels":[]})
        )
        .await
        .status(),
        StatusCode::UNPROCESSABLE_ENTITY
    );
}

#[tokio::test]
async fn admin_approval_revocation_and_last_admin_protection() {
    let app = TestApp::new().await;
    let admin = app.account("admin", true).await;
    let member = app.account("member", false).await;
    let admin_auth = app.credentials(&admin).await;
    let member_auth = app.credentials(&member).await;
    assert_eq!(
        app.request("GET", "/api/v1/me", Some(&member_auth), Value::Null)
            .await
            .status(),
        StatusCode::UNAUTHORIZED
    );
    let member_path = format!("/api/v1/users/{}", member.id);
    let result = app
        .request(
            "PATCH",
            &member_path,
            Some(&admin_auth),
            json!({"role":"member","status":"active"}),
        )
        .await;
    assert_eq!(result.status(), StatusCode::OK);
    let users = body(
        app.request("GET", "/api/v1/users", Some(&admin_auth), Value::Null)
            .await,
    )
    .await;
    assert_eq!(users.as_array().expect("users").len(), 2);
    assert_eq!(users[1]["email"], "member@example.test");
    assert_eq!(
        app.request("GET", "/api/v1/users", Some(&member_auth), Value::Null)
            .await
            .status(),
        StatusCode::FORBIDDEN
    );
    let own_path = format!("/api/v1/users/{}", admin.id);
    assert_eq!(
        app.request(
            "PATCH",
            &own_path,
            Some(&admin_auth),
            json!({"role":"member","status":"active"})
        )
        .await
        .status(),
        StatusCode::CONFLICT
    );
    assert_eq!(
        app.request(
            "PATCH",
            &member_path,
            Some(&member_auth),
            json!({"role":"admin","status":"active"})
        )
        .await
        .status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        app.request(
            "PATCH",
            &member_path,
            Some(&admin_auth),
            json!({"role":"member","status":"disabled"})
        )
        .await
        .status(),
        StatusCode::OK
    );
    assert_eq!(
        app.request("GET", "/api/v1/me", Some(&member_auth), Value::Null)
            .await
            .status(),
        StatusCode::UNAUTHORIZED
    );
    let sessions: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM sessions WHERE user_id = ?")
        .bind(&member.id)
        .fetch_one(&app.state.pool)
        .await
        .expect("session count");
    assert_eq!(sessions, 0);
}

#[tokio::test]
async fn concurrent_admin_removal_keeps_one_active_admin() {
    let app = TestApp::new().await;
    let first = app.account("first", true).await;
    let second = app.account("second", false).await;
    sqlx::query("UPDATE users SET role='admin', status='active' WHERE id = ?")
        .bind(&second.id)
        .execute(&app.state.pool)
        .await
        .expect("promote");
    let credentials = app.credentials(&first).await;
    let first_path = format!("/api/v1/users/{}", first.id);
    let second_path = format!("/api/v1/users/{}", second.id);
    let (a, b) = tokio::join!(
        app.request(
            "PATCH",
            &first_path,
            Some(&credentials),
            json!({"role":"member","status":"active"})
        ),
        app.request(
            "PATCH",
            &second_path,
            Some(&credentials),
            json!({"role":"member","status":"active"})
        )
    );
    assert!(a.status().is_success() || b.status().is_success());
    let count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM users WHERE role='admin' AND status='active'")
            .fetch_one(&app.state.pool)
            .await
            .expect("count");
    assert_eq!(count, 1);
}

#[tokio::test]
async fn local_name_survives_login_email_refresh_and_issuer_subject_define_identity() {
    let app = TestApp::new().await;
    let admin = app.account("admin", true).await;
    let credentials = app.credentials(&admin).await;
    assert_eq!(
        app.request(
            "PATCH",
            "/api/v1/me",
            Some(&credentials),
            json!({"display_name":" My name "})
        )
        .await
        .status(),
        StatusCode::OK
    );
    let mut updated = identity("admin");
    updated.email = "new@example.test".into();
    updated.display_name = "Provider name".into();
    let user = storage::register_identity(
        &app.state.pool,
        app.state.config.oidc.issuer.as_str(),
        updated,
        false,
    )
    .await
    .expect("refresh");
    assert_eq!(user.id, admin.id);
    assert_eq!(user.display_name, "My name");
    assert_eq!(user.email, "new@example.test");
    let other = storage::register_identity(
        &app.state.pool,
        "https://different.example/",
        identity("admin"),
        false,
    )
    .await
    .expect("different issuer");
    assert_ne!(other.id, admin.id);
    assert_eq!(other.status, AccountStatus::Pending);
}

#[tokio::test]
async fn login_uses_pkce_browser_binding_and_expiring_one_time_state() {
    let app = TestApp::new().await;
    assert_eq!(
        app.request("POST", "/auth/login", None, json!({}))
            .await
            .status(),
        StatusCode::FORBIDDEN
    );
    let response = app
        .request(
            "POST",
            "/auth/login",
            None,
            json!({"bootstrap_secret":app.state.config.bootstrap_secret}),
        )
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    let cookie = response.headers()["set-cookie"]
        .to_str()
        .expect("cookie")
        .to_owned();
    assert!(cookie.contains("HttpOnly"));
    assert!(cookie.contains("Secure"));
    assert!(cookie.contains("SameSite=Lax"));
    let data = body(response).await;
    let url = url::Url::parse(data["url"].as_str().expect("url")).expect("auth url");
    let query: std::collections::HashMap<_, _> = url.query_pairs().into_owned().collect();
    assert_eq!(query["code_challenge_method"], "S256");
    assert_eq!(
        query["redirect_uri"],
        "https://tasks.example.test/auth/callback"
    );
    assert!(query["scope"].contains("openid"));
    assert!(query["scope"].contains("email"));
    let callback = format!("/auth/callback?state={}&code=unused", query["state"]);
    assert_eq!(
        app.request("GET", &callback, None, Value::Null)
            .await
            .status(),
        StatusCode::UNAUTHORIZED
    );
    let wrong = Request::builder()
        .uri(&callback)
        .header("cookie", "__Host-taskoutpost_login=wrong")
        .body(Body::empty())
        .expect("request");
    assert_eq!(app.raw(wrong).await.status(), StatusCode::UNAUTHORIZED);
    sqlx::query("UPDATE login_attempts SET expires_at = 0")
        .execute(&app.state.pool)
        .await
        .expect("expire");
    let expired = Request::builder()
        .uri(&callback)
        .header("cookie", cookie.split(';').next().expect("cookie pair"))
        .body(Body::empty())
        .expect("request");
    assert_eq!(app.raw(expired).await.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn logout_and_expiry_revoke_authentication() {
    let app = TestApp::new().await;
    let user = app.account("admin", true).await;
    let credentials = app.credentials(&user).await;
    let response = app
        .request("POST", "/auth/logout", Some(&credentials), Value::Null)
        .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert!(
        response.headers()["set-cookie"]
            .to_str()
            .expect("cookie")
            .contains("Max-Age=0")
    );
    assert_eq!(
        app.request("GET", "/api/v1/me", Some(&credentials), Value::Null)
            .await
            .status(),
        StatusCode::UNAUTHORIZED
    );
    let credentials = app.credentials(&user).await;
    sqlx::query("UPDATE sessions SET expires_at = 0")
        .execute(&app.state.pool)
        .await
        .expect("expire");
    assert_eq!(
        app.request("GET", "/api/v1/me", Some(&credentials), Value::Null)
            .await
            .status(),
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn config_rejects_unsafe_urls_unknown_fields_and_invalid_limits() {
    let app = TestApp::new().await;
    let mut config = (*app.state.config).clone();
    config.public_url = "http://tasks.example.test".parse().expect("URL");
    assert!(config.validate().is_err());
    config.allow_insecure_loopback = true;
    assert!(config.validate().is_err());
    config.public_url = "http://127.0.0.1:3000".parse().expect("URL");
    assert!(config.validate().is_ok());
    for url in [
        "https://user:password@example.test",
        "https://example.test/?secret=1",
        "https://example.test/app/",
    ] {
        config.public_url = url.parse().expect("URL");
        assert!(config.validate().is_err());
    }
    config.public_url = app.state.config.public_url.clone();
    config.session_hours = 0;
    assert!(config.validate().is_err());
    config.session_hours = 1;
    config.bootstrap_secret = "short".into();
    assert!(config.validate().is_err());
    let mut value = serde_json::to_value(&*app.state.config).expect("JSON");
    value["secret_mistake"] = json!("sensitive-value");
    let path = app._directory.path().join("bad-config.json");
    std::fs::write(&path, value.to_string()).expect("config file");
    let error = Config::load_with(&path, true, |_| None)
        .err()
        .expect("rejected")
        .to_string();
    assert!(!error.contains("sensitive-value"));
}

#[tokio::test]
async fn environment_overrides_config_file_and_can_replace_it() {
    let app = TestApp::new().await;
    let directory = app._directory.path();
    let file = directory.join("config.json");
    std::fs::write(
        &file,
        serde_json::to_string(&*app.state.config).expect("JSON"),
    )
    .expect("config file");
    let secret = directory.join("client-secret");
    std::fs::write(&secret, "secret-from-file\r\n").expect("secret file");
    let variables = |pairs: Vec<(&'static str, String)>| {
        move |name: &str| {
            pairs
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| value.into())
        }
    };

    let config = Config::load_with(
        &file,
        true,
        variables(vec![
            (
                "TASKOUTPOST_PUBLIC_URL",
                "https://other.example.test".into(),
            ),
            ("TASKOUTPOST_SESSION_HOURS", "24".into()),
            ("TASKOUTPOST_OIDC_CLIENT_ID", "client-from-env".into()),
            (
                "TASKOUTPOST_OIDC_CLIENT_SECRET_FILE",
                secret.display().to_string(),
            ),
        ]),
    )
    .expect("overridden config");
    assert_eq!(config.public_url.as_str(), "https://other.example.test/");
    assert_eq!(config.session_hours, 24);
    assert_eq!(config.oidc.client_id, "client-from-env");
    assert_eq!(config.oidc.client_secret, "secret-from-file");
    assert_eq!(config.oidc.issuer, app.state.config.oidc.issuer);
    assert_eq!(config.bind, app.state.config.bind);

    let complete = vec![
        ("TASKOUTPOST_BIND", "0.0.0.0:3000".to_owned()),
        (
            "TASKOUTPOST_PUBLIC_URL",
            "https://tasks.example.test".into(),
        ),
        ("TASKOUTPOST_DATABASE_DIRECTORY", "/data".into()),
        ("TASKOUTPOST_BOOTSTRAP_SECRET", "b".repeat(32)),
        ("TASKOUTPOST_OIDC_ISSUER", "https://id.example.test".into()),
        ("TASKOUTPOST_OIDC_CLIENT_ID", "client".into()),
        ("TASKOUTPOST_OIDC_CLIENT_SECRET", "secret".into()),
    ];
    let missing = directory.join("missing.json");
    let config =
        Config::load_with(&missing, false, variables(complete.clone())).expect("environment only");
    assert_eq!(config.database_directory, std::path::PathBuf::from("/data"));
    assert_eq!(config.oidc.display_name, "OpenID Connect");
    assert!(Config::load_with(&missing, true, variables(complete.clone())).is_err());
    let partial = Config::load_with(&missing, false, variables(complete[1..].to_vec()))
        .err()
        .expect("bind missing")
        .to_string();
    assert!(partial.contains("missing field `bind`"), "{partial}");

    for (pairs, expected) in [
        (
            vec![("TASKOUTPOST_SESSION_HOURS", "sensitive-value".to_owned())],
            "TASKOUTPOST_SESSION_HOURS must be a whole number",
        ),
        (
            vec![("TASKOUTPOST_ALLOW_INSECURE_LOOPBACK", "yes".into())],
            "must be true or false",
        ),
        (
            vec![("TASKOUTPOST_BIND", "sensitive-value".into())],
            "TASKOUTPOST_BIND must be an IP address and port",
        ),
        (
            vec![("TASKOUTPOST_OIDC_CLIENT_ID", " ".into())],
            "TASKOUTPOST_OIDC_CLIENT_ID is set but empty",
        ),
        (
            vec![
                ("TASKOUTPOST_OIDC_CLIENT_SECRET", "sensitive-value".into()),
                (
                    "TASKOUTPOST_OIDC_CLIENT_SECRET_FILE",
                    secret.display().to_string(),
                ),
            ],
            "Set only one of",
        ),
        (
            vec![(
                "TASKOUTPOST_BOOTSTRAP_SECRET_FILE",
                directory.join("absent").display().to_string(),
            )],
            "Cannot read the file named by TASKOUTPOST_BOOTSTRAP_SECRET_FILE",
        ),
    ] {
        let error = format!(
            "{:#}",
            Config::load_with(&file, true, variables(pairs))
                .err()
                .expect("rejected")
        );
        assert!(error.contains(expected), "{error}");
        assert!(!error.contains("sensitive-value"), "{error}");
    }
    assert_eq!(
        crate::config::environment_overrides(variables(complete[..2].to_vec())),
        ["TASKOUTPOST_BIND", "TASKOUTPOST_PUBLIC_URL"]
    );
}

async fn text(response: Response) -> String {
    String::from_utf8(
        response
            .into_body()
            .collect()
            .await
            .expect("body")
            .to_bytes()
            .to_vec(),
    )
    .expect("utf-8 body")
}

async fn next_frame(body: &mut Body) -> Option<Result<axum::body::Bytes, axum::Error>> {
    tokio::time::timeout(std::time::Duration::from_secs(5), body.frame())
        .await
        .expect("frame in time")
        .map(|frame| frame.map(|frame| frame.into_data().expect("data frame")))
}

async fn get_log(app: &TestApp, path: &str, secret: Option<&str>) -> Response {
    let mut builder = Request::builder().uri(path);
    if let Some(secret) = secret {
        builder = builder.header("authorization", format!("Bearer {secret}"));
    }
    app.raw(builder.body(Body::empty()).expect("log request"))
        .await
}

#[tokio::test]
async fn log_endpoint_requires_the_bootstrap_secret_and_supports_cursors() {
    let app = TestApp::new().await;
    let secret = app.state.config.bootstrap_secret.clone();
    app.state.logs.push("first line\nsecond line\n");
    for supplied in [None, Some("wrong-secret"), Some("")] {
        let response = get_log(&app, "/log", supplied).await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(response.headers()["www-authenticate"], "Bearer");
        assert!(!text(response).await.contains("first line"));
    }
    let response = get_log(&app, "/log", Some(&secret)).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers()["content-type"],
        "text/plain; charset=utf-8"
    );
    let cursor = response.headers()["x-log-cursor"]
        .to_str()
        .expect("cursor")
        .to_owned();
    assert_eq!(text(response).await, "first line\nsecond line\n");
    app.state.logs.push("third line\n");
    let response = get_log(&app, &format!("/log?since={cursor}"), Some(&secret)).await;
    assert_eq!(response.headers()["x-log-cursor"], "3");
    assert_eq!(text(response).await, "third line\n");
    // A cursor from before a restart replays the whole buffer.
    let response = get_log(&app, "/log?since=999", Some(&secret)).await;
    assert_eq!(
        text(response).await,
        "first line\nsecond line\nthird line\n"
    );
    assert_eq!(
        get_log(&app, "/log?unknown=1", Some(&secret))
            .await
            .status(),
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn log_follow_streams_new_lines_until_the_buffer_closes() {
    let app = TestApp::new().await;
    let secret = app.state.config.bootstrap_secret.clone();
    app.state.logs.push("before\n");
    let response = get_log(&app, "/log?follow=true", Some(&secret)).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["x-accel-buffering"], "no");
    let mut body = response.into_body();
    let first = next_frame(&mut body)
        .await
        .expect("first frame")
        .expect("frame");
    assert_eq!(first, "before\n");
    app.state.logs.push("after\n");
    let second = next_frame(&mut body)
        .await
        .expect("second frame")
        .expect("frame");
    assert_eq!(second, "after\n");
    app.state.logs.close();
    assert!(next_frame(&mut body).await.is_none());
}

#[tokio::test]
async fn rejections_and_requests_are_logged_without_secrets_or_queries() {
    let app = TestApp::new().await;
    let logs = test_logs();
    let response = app
        .raw(
            Request::builder()
                .method("POST")
                .uri("/auth/login")
                .header("origin", "https://proxy.example.test")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"bootstrap_secret":"guess-guess"}"#))
                .expect("login request"),
        )
        .await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    app.request(
        "POST",
        "/auth/login",
        None,
        json!({"bootstrap_secret":"guess-guess"}),
    )
    .await;
    app.request(
        "GET",
        "/auth/callback?state=s&code=authorization-code-value",
        None,
        Value::Null,
    )
    .await;
    app.request(
        "GET",
        "/auth/native/native-request-id-value",
        None,
        Value::Null,
    )
    .await;
    let text = logs.since(0).lines.join("\n");
    assert!(text.contains("path=/auth/native/{id}"), "{text}");
    assert!(!text.contains("native-request-id-value"), "{text}");
    assert!(text.contains("Origin does not match public_url"), "{text}");
    assert!(
        text.contains("expected=https://tasks.example.test"),
        "{text}"
    );
    assert!(text.contains("https://proxy.example.test"), "{text}");
    assert!(
        text.contains("bootstrap secret missing or incorrect"),
        "{text}"
    );
    assert!(text.contains("path=/auth/callback"), "{text}");
    assert!(!text.contains("authorization-code-value"), "{text}");
    assert!(!text.contains("guess-guess"), "{text}");
}
