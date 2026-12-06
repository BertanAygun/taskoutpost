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
    config::Config,
    models::{AccountStatus, Role},
    oidc::{Identity, Oidc},
    storage,
};

struct TestApp {
    state: AppState,
    _directory: tempfile::TempDir,
}

impl TestApp {
    async fn native(&self, method: &str, path: &str, token: Option<&str>, body: Value) -> Response {
        let mut builder = Request::builder()
            .method(method)
            .uri(path)
            .header("content-type", "application/json");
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
        let directory = tempfile::tempdir().expect("temporary database");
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
        Self {
            state: AppState {
                config: Arc::new(config),
                pool,
                oidc: Arc::new(oidc),
            },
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
    let task = body(
        app.native(
            "POST",
            "/api/v1/tasks",
            Some(token),
            json!({"title":"Native task"}),
        )
        .await,
    )
    .await;
    assert_eq!(task["title"], "Native task");
    let path = format!(
        "/api/v1/tasks/{}/complete",
        task["id"].as_str().expect("task ID")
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
        app.native("GET", "/api/v1/tasks", Some(&token), Value::Null)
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
    let task = body(
        app.request(
            "POST",
            "/api/v1/tasks",
            Some(&admin_auth),
            json!({"title":"Admin private task"}),
        )
        .await,
    )
    .await;
    assert_eq!(
        body(
            app.native("GET", "/api/v1/tasks", Some(&token), Value::Null)
                .await
        )
        .await,
        json!([])
    );
    assert_eq!(
        app.native(
            "POST",
            &format!(
                "/api/v1/tasks/{}/complete",
                task["id"].as_str().expect("ID")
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
    let admin_auth = app.credentials(&admin).await;
    let member_auth = app.credentials(&member).await;
    let response = app
        .request(
            "POST",
            "/api/v1/tasks",
            Some(&admin_auth),
            json!({"title":"  First task  "}),
        )
        .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let task = body(response).await;
    assert_eq!(task["title"], "First task");
    assert!(task["completed_at"].is_null());
    chrono::DateTime::parse_from_rfc3339(task["created_at"].as_str().expect("date"))
        .expect("UTC timestamp");
    assert!(task["created_at"].as_str().expect("date").ends_with('Z'));
    let id = task["id"].as_str().expect("id");
    assert_eq!(
        body(
            app.request("GET", "/api/v1/tasks", Some(&member_auth), Value::Null)
                .await
        )
        .await,
        json!([])
    );
    let complete = format!("/api/v1/tasks/{id}/complete");
    assert_eq!(
        app.request("POST", &complete, Some(&member_auth), Value::Null)
            .await
            .status(),
        StatusCode::NOT_FOUND
    );
    let first = body(
        app.request("POST", &complete, Some(&admin_auth), Value::Null)
            .await,
    )
    .await;
    let second = body(
        app.request("POST", &complete, Some(&admin_auth), Value::Null)
            .await,
    )
    .await;
    assert_eq!(first, second);
    assert_eq!(first["created_at"], task["created_at"]);
    assert!(
        first["completed_at"]
            .as_str()
            .expect("completed")
            .ends_with('Z')
    );
    let pool = storage::connect(&app.state.config)
        .await
        .expect("reopen database");
    let completed: Option<String> =
        sqlx::query_scalar("SELECT completed_at FROM tasks WHERE id = ?")
            .bind(id)
            .fetch_one(&pool)
            .await
            .expect("persisted task");
    assert_eq!(completed.as_deref(), first["completed_at"].as_str());
}

#[tokio::test]
async fn mutations_require_origin_csrf_and_valid_input() {
    let app = TestApp::new().await;
    let admin = app.account("admin", true).await;
    let credentials = app.credentials(&admin).await;
    assert_eq!(
        app.request("GET", "/api/v1/tasks", None, Value::Null)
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
            app.request(
                "POST",
                "/api/v1/tasks",
                Some(&credentials),
                json!({"title":title})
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
            .uri("/api/v1/tasks")
            .header("origin", origin)
            .header("x-csrf-token", csrf)
            .header(
                "cookie",
                format!("__Host-taskoutpost_session={}", credentials.0),
            )
            .header("content-type", "application/json")
            .body(Body::from(r#"{"title":"CSRF attempt"}"#))
            .expect("request");
        assert_eq!(app.raw(request).await.status(), StatusCode::FORBIDDEN);
    }
    let request = Request::builder()
        .method("POST")
        .uri("/api/v1/tasks")
        .header(
            "cookie",
            format!("__Host-taskoutpost_session={}", credentials.0),
        )
        .header("content-type", "application/json")
        .body(Body::from(r#"{"title":"No origin or token"}"#))
        .expect("request");
    assert_eq!(app.raw(request).await.status(), StatusCode::FORBIDDEN);
    assert_eq!(
        app.request(
            "POST",
            "/api/v1/tasks",
            Some(&credentials),
            json!({"title":"Task", "due_date":"2026-01-01"})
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
    let error = Config::load(&path).err().expect("rejected").to_string();
    assert!(!error.contains("sensitive-value"));
}
