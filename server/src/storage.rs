use std::{borrow::Cow, time::Duration};

use sqlx::{
    ConnectOptions, Connection, SqliteConnection, SqlitePool,
    migrate::{Migration, Migrator},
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
    // Migrate before opening the pool: a connection that read the old schema can
    // describe later queries with stale column lists.
    let mut connection = options.connect().await?;
    let migrator = migrator();
    repair_line_ending_checksums(&mut connection, &migrator).await?;
    migrator.run(&mut connection).await?;
    connection.close().await?;
    Ok(SqlitePoolOptions::new()
        .max_connections(5)
        .connect_with(options)
        .await?)
}

/// Embedded migrations with LF line endings, so recorded checksums do not depend
/// on the checkout used to build the executable.
pub fn migrator() -> Migrator {
    let mut migrator = sqlx::migrate!();
    migrator.migrations = migrator
        .migrations
        .iter()
        .map(|migration| {
            Migration::new(
                migration.version,
                migration.description.clone(),
                migration.migration_type,
                Cow::Owned(migration.sql.replace("\r\n", "\n")),
                migration.no_tx,
            )
        })
        .collect::<Vec<_>>()
        .into();
    migrator
}

/// Earlier executables recorded checksums of CRLF checkouts. Accept those records
/// for unchanged migrations by rewriting them to the LF checksum.
async fn repair_line_ending_checksums(
    connection: &mut SqliteConnection,
    migrator: &Migrator,
) -> anyhow::Result<()> {
    let tracked: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = '_sqlx_migrations')",
    )
    .fetch_one(&mut *connection)
    .await?;
    if !tracked {
        return Ok(());
    }
    for migration in migrator.iter() {
        let crlf = Migration::new(
            migration.version,
            migration.description.clone(),
            migration.migration_type,
            Cow::Owned(migration.sql.replace('\n', "\r\n")),
            migration.no_tx,
        );
        let repaired = sqlx::query(
            "UPDATE _sqlx_migrations SET checksum = ? WHERE version = ? AND checksum = ?",
        )
        .bind(migration.checksum.as_ref())
        .bind(migration.version)
        .bind(crlf.checksum.as_ref())
        .execute(&mut *connection)
        .await?
        .rows_affected();
        if repaired > 0 {
            tracing::info!(
                version = migration.version,
                "Normalized the recorded migration checksum to LF line endings"
            );
        }
    }
    Ok(())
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
