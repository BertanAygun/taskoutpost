use std::time::Duration;

use sqlx::{
    SqlitePool,
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions},
};

use crate::{
    config::Config,
    models::{AccountStatus, Role, User, timestamp},
    oidc::Identity,
};

pub async fn connect(config: &Config) -> anyhow::Result<SqlitePool> {
    std::fs::create_dir_all(&config.database_directory)?;
    let options = SqliteConnectOptions::new()
        .filename(config.database_directory.join("taskoutpost.db"))
        .create_if_missing(true)
        .foreign_keys(true)
        .journal_mode(SqliteJournalMode::Wal)
        .busy_timeout(Duration::from_secs(5));
    let pool = SqlitePoolOptions::new()
        .max_connections(5)
        .connect_with(options)
        .await?;
    sqlx::migrate!().run(&pool).await?;
    Ok(pool)
}

pub async fn register_identity(
    pool: &SqlitePool,
    issuer: &str,
    identity: Identity,
    bootstrap: bool,
) -> Result<User, sqlx::Error> {
    let mut tx = pool.begin().await?;
    // Take the write lock before reading bootstrap state, including concurrent callbacks.
    sqlx::query("UPDATE app_state SET bootstrapped = bootstrapped WHERE id = 1")
        .execute(&mut *tx)
        .await?;
    let existing: Option<String> =
        sqlx::query_scalar("SELECT id FROM users WHERE issuer = ? AND subject = ?")
            .bind(issuer)
            .bind(&identity.subject)
            .fetch_optional(&mut *tx)
            .await?;
    let id = if let Some(id) = existing {
        sqlx::query(
            "UPDATE users SET email = ?, display_name = CASE WHEN custom_display_name = 0 \
             THEN ? ELSE display_name END WHERE id = ?",
        )
        .bind(&identity.email)
        .bind(&identity.display_name)
        .bind(&id)
        .execute(&mut *tx)
        .await?;
        id
    } else {
        let initialized: bool =
            sqlx::query_scalar("SELECT bootstrapped FROM app_state WHERE id = 1")
                .fetch_one(&mut *tx)
                .await?;
        let first = !initialized && bootstrap;
        let id = uuid::Uuid::new_v4().to_string();
        sqlx::query(
            "INSERT INTO users (id, issuer, subject, display_name, email, role, status, created_at) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&id)
        .bind(issuer)
        .bind(&identity.subject)
        .bind(&identity.display_name)
        .bind(&identity.email)
        .bind(if first { Role::Admin } else { Role::Member })
        .bind(if first { AccountStatus::Active } else { AccountStatus::Pending })
        .bind(timestamp())
        .execute(&mut *tx)
        .await?;
        if first {
            sqlx::query("UPDATE app_state SET bootstrapped = 1 WHERE id = 1")
                .execute(&mut *tx)
                .await?;
        }
        id
    };
    let user = sqlx::query_as::<_, User>("SELECT * FROM users WHERE id = ?")
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(user)
}
