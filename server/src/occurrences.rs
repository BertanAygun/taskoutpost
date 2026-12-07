use chrono::{DateTime, NaiveDate, Utc};
use chrono_tz::Tz;
use serde::Serialize;
use sqlx::{FromRow, Sqlite, SqlitePool, Transaction};

use crate::{
    error::{AppError, AppResult},
    models::format_instant,
    schedule::{self, Interval, Mode, Recurrence, Unit},
};

/// Per-transaction and per-request limits for fixed-schedule catch-up (ADR 13).
pub const BATCH_TRANSITIONS: usize = 100;
pub const REQUEST_TRANSITIONS: usize = 500;

#[derive(Clone, Copy, Debug, Serialize, sqlx::Type, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
#[sqlx(rename_all = "snake_case")]
pub enum Status {
    Pending,
    Completed,
    NotDone,
    Cancelled,
}

#[derive(Clone, Copy, Debug, Serialize, sqlx::Type, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
#[sqlx(rename_all = "snake_case")]
pub enum ClosureReason {
    Completed,
    Superseded,
    Cancelled,
}

#[derive(Debug, FromRow)]
pub struct OccurrenceRow {
    id: String,
    definition_id: String,
    revision_id: String,
    title_snapshot: String,
    due_date: Option<String>,
    status: Status,
    created_at: String,
    completed_at: Option<String>,
    closed_at: Option<String>,
    closure_reason: Option<ClosureReason>,
    mode: Mode,
    interval_count: Option<i64>,
    interval_unit: Option<Unit>,
    timezone: Option<String>,
    tags: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct Occurrence {
    pub id: String,
    pub definition_id: String,
    pub revision_id: String,
    pub title: String,
    pub due_date: Option<String>,
    pub status: Status,
    pub created_at: String,
    pub completed_at: Option<String>,
    pub closed_at: Option<String>,
    pub closure_reason: Option<ClosureReason>,
    pub recurrence: Option<Recurrence>,
    pub tags: Vec<String>,
}

impl From<OccurrenceRow> for Occurrence {
    fn from(row: OccurrenceRow) -> Self {
        Self {
            recurrence: Recurrence::from_parts(row.mode, row.interval_count, row.interval_unit),
            tags: crate::tags::split(row.tags),
            id: row.id,
            definition_id: row.definition_id,
            revision_id: row.revision_id,
            title: row.title_snapshot,
            due_date: row.due_date,
            status: row.status,
            created_at: row.created_at,
            completed_at: row.completed_at,
            closed_at: row.closed_at,
            closure_reason: row.closure_reason,
        }
    }
}

pub fn occurrence_select() -> String {
    format!(
        "SELECT o.id, o.definition_id, o.revision_id, o.title_snapshot, o.due_date, o.status, \
         o.created_at, o.completed_at, o.closed_at, o.closure_reason, r.mode, r.interval_count, \
         r.interval_unit, r.timezone, {} AS tags \
         FROM task_occurrences o JOIN schedule_revisions r ON r.id = o.revision_id",
        crate::tags::OCCURRENCE_TAGS
    )
}

pub fn conflict(code: &'static str, message: &'static str) -> AppError {
    AppError::new(axum::http::StatusCode::CONFLICT, code, message)
}

fn catch_up() -> AppError {
    AppError::unavailable(
        "schedule_catch_up",
        "Schedules are catching up; retry shortly",
    )
}

fn schedule_error() -> AppError {
    AppError::unavailable(
        "schedule_error",
        "A schedule could not be generated; contact the administrator",
    )
}

/// Takes SQLite's write lock before reading state that a transaction updates.
pub async fn write_lock(tx: &mut Transaction<'_, Sqlite>) -> AppResult<()> {
    sqlx::query("UPDATE app_state SET bootstrapped = bootstrapped WHERE id = 1")
        .execute(&mut **tx)
        .await?;
    Ok(())
}

#[derive(FromRow)]
struct FixedRevision {
    id: String,
    definition_id: String,
    title: String,
    anchor_date: Option<String>,
    timezone: Option<String>,
    interval_count: Option<i64>,
    interval_unit: Option<Unit>,
    next_index: i64,
}

struct Plan {
    timezone: Tz,
    anchor: NaiveDate,
    interval: Interval,
    next_index: u32,
}

impl FixedRevision {
    fn plan(&self) -> Option<Plan> {
        Some(Plan {
            timezone: schedule::parse_timezone(self.timezone.as_deref()?)?,
            anchor: schedule::parse_date(self.anchor_date.as_deref()?)?,
            interval: Interval {
                count: u32::try_from(self.interval_count?).ok()?,
                unit: self.interval_unit?,
            },
            next_index: u32::try_from(self.next_index).ok()?,
        })
    }
}

impl Plan {
    /// The next scheduled date if it is due today or earlier.
    fn due(&self, now: DateTime<Utc>) -> Option<NaiveDate> {
        self.interval
            .add(self.anchor, self.next_index)
            .filter(|date| *date <= schedule::local_date(now, self.timezone))
    }
}

async fn fixed_revisions(
    executor: impl sqlx::SqliteExecutor<'_>,
    owner: &str,
    definition: Option<&str>,
) -> AppResult<Vec<FixedRevision>> {
    Ok(sqlx::query_as(
        "SELECT r.id, r.definition_id, d.title, r.anchor_date, r.timezone, r.interval_count, \
         r.interval_unit, r.next_index FROM schedule_revisions r \
         JOIN task_definitions d ON d.id = r.definition_id AND d.owner_id = r.owner_id \
         WHERE r.owner_id = ? AND (? IS NULL OR r.definition_id = ?) AND r.mode = 'fixed' \
         AND r.effective_until IS NULL AND r.generation_state = 'ready' AND d.state = 'active' \
         ORDER BY r.definition_id",
    )
    .bind(owner)
    .bind(definition)
    .bind(definition)
    .fetch_all(executor)
    .await?)
}

async fn has_schedule_error(
    executor: impl sqlx::SqliteExecutor<'_>,
    owner: &str,
    definition: Option<&str>,
) -> AppResult<bool> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM schedule_revisions WHERE owner_id = ? \
         AND (? IS NULL OR definition_id = ?) AND effective_until IS NULL \
         AND generation_state = 'error')",
    )
    .bind(owner)
    .bind(definition)
    .bind(definition)
    .fetch_one(executor)
    .await?)
}

/// Materializes due fixed dates inside an already locked transaction. Returns
/// the number of transitions made and whether more due work remains.
pub async fn advance(
    tx: &mut Transaction<'_, Sqlite>,
    owner: &str,
    definition: Option<&str>,
    now: DateTime<Utc>,
    budget: usize,
) -> AppResult<(usize, bool)> {
    let mut used = 0;
    for revision in fixed_revisions(&mut **tx, owner, definition).await? {
        let Some(mut plan) = revision.plan() else {
            sqlx::query(
                "UPDATE schedule_revisions SET generation_state = 'error', \
                 error_code = 'invalid_schedule' WHERE id = ?",
            )
            .bind(&revision.id)
            .execute(&mut **tx)
            .await?;
            tracing::error!(revision = %revision.id, "Stored schedule is invalid");
            continue;
        };
        while let Some(date) = plan.due(now) {
            if used == budget {
                return Ok((used, true));
            }
            transition(tx, owner, &revision, &plan, date, now).await?;
            plan.next_index = plan
                .next_index
                .checked_add(1)
                .ok_or_else(crate::error::internal)?;
            used += 1;
        }
    }
    Ok((used, false))
}

/// Closes an unfinished predecessor as not done and inserts the next dated
/// occurrence, then advances the revision cursor.
async fn transition(
    tx: &mut Transaction<'_, Sqlite>,
    owner: &str,
    revision: &FixedRevision,
    plan: &Plan,
    date: NaiveDate,
    now: DateTime<Utc>,
) -> AppResult<()> {
    let id = uuid::Uuid::new_v4().to_string();
    let due = schedule::format_date(date);
    let closed_at = schedule::start_of_day(date, plan.timezone)
        .map(format_instant)
        .ok_or_else(crate::error::internal)?;
    sqlx::query(
        "UPDATE task_occurrences SET status = 'not_done', closed_at = ?, \
         closure_reason = 'superseded', superseded_by_id = ?, version = version + 1 \
         WHERE definition_id = ? AND owner_id = ? AND status = 'pending'",
    )
    .bind(&closed_at)
    .bind(&id)
    .bind(&revision.definition_id)
    .bind(owner)
    .execute(&mut **tx)
    .await?;
    let latest: Option<String> = sqlx::query_scalar(
        "SELECT id FROM task_occurrences WHERE definition_id = ? AND status <> 'cancelled' \
         AND due_date IS NOT NULL ORDER BY due_date DESC LIMIT 1",
    )
    .bind(&revision.definition_id)
    .fetch_optional(&mut **tx)
    .await?;
    sqlx::query(
        "INSERT INTO task_occurrences (id, definition_id, revision_id, owner_id, \
         title_snapshot, due_date, status, created_at, predecessor_id) \
         VALUES (?, ?, ?, ?, ?, ?, 'pending', ?, ?)",
    )
    .bind(&id)
    .bind(&revision.definition_id)
    .bind(&revision.id)
    .bind(owner)
    .bind(&revision.title)
    .bind(due)
    .bind(format_instant(now))
    .bind(latest)
    .execute(&mut **tx)
    .await?;
    crate::tags::snapshot(tx, owner, &revision.definition_id, &id).await?;
    sqlx::query("UPDATE schedule_revisions SET next_index = next_index + 1 WHERE id = ?")
        .bind(&revision.id)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

/// Brings fixed schedules up to date in bounded batches before a read.
pub async fn reconcile(
    pool: &SqlitePool,
    clock: &dyn crate::clock::Clock,
    owner: &str,
    definition: Option<&str>,
) -> AppResult<()> {
    let now = clock.now();
    let pending = fixed_revisions(pool, owner, definition)
        .await?
        .iter()
        .any(|revision| revision.plan().is_none_or(|plan| plan.due(now).is_some()));
    if pending {
        let mut total = 0;
        loop {
            let mut tx = pool.begin().await?;
            write_lock(&mut tx).await?;
            let now = clock.now();
            let (used, remaining) =
                advance(&mut tx, owner, definition, now, BATCH_TRANSITIONS).await?;
            tx.commit().await?;
            total += used;
            if !remaining {
                break;
            }
            if total >= REQUEST_TRANSITIONS {
                return Err(catch_up());
            }
        }
    }
    if has_schedule_error(pool, owner, definition).await? {
        return Err(schedule_error());
    }
    Ok(())
}

pub async fn find(
    executor: impl sqlx::SqliteExecutor<'_>,
    owner: &str,
    id: &str,
) -> AppResult<Option<OccurrenceRow>> {
    Ok(sqlx::query_as(&format!(
        "{} WHERE o.id = ? AND o.owner_id = ?",
        occurrence_select()
    ))
    .bind(id)
    .bind(owner)
    .fetch_optional(executor)
    .await?)
}

fn not_found() -> AppError {
    AppError::new(
        axum::http::StatusCode::NOT_FOUND,
        "not_found",
        "Task not found",
    )
}

pub async fn definition_of(pool: &SqlitePool, owner: &str, id: &str) -> AppResult<String> {
    sqlx::query_scalar("SELECT definition_id FROM task_occurrences WHERE id = ? AND owner_id = ?")
        .bind(id)
        .bind(owner)
        .fetch_optional(pool)
        .await?
        .ok_or_else(not_found)
}

#[derive(Serialize)]
pub struct Completion {
    pub occurrence: Occurrence,
    pub next_occurrence: Option<Occurrence>,
    /// Next scheduled date, also for fixed schedules whose next occurrence is
    /// created on that date.
    pub next_due_date: Option<String>,
}

async fn next_fixed_date(
    executor: impl sqlx::SqliteExecutor<'_>,
    revision: &str,
) -> AppResult<Option<String>> {
    let row: Option<FixedRevision> = sqlx::query_as(
        "SELECT r.id, r.definition_id, d.title, r.anchor_date, r.timezone, r.interval_count, \
         r.interval_unit, r.next_index FROM schedule_revisions r \
         JOIN task_definitions d ON d.id = r.definition_id \
         WHERE r.id = ? AND r.mode = 'fixed'",
    )
    .bind(revision)
    .fetch_optional(executor)
    .await?;
    Ok(row.as_ref().and_then(FixedRevision::plan).and_then(|plan| {
        plan.interval
            .add(plan.anchor, plan.next_index)
            .map(schedule::format_date)
    }))
}

async fn successor(
    executor: impl sqlx::SqliteExecutor<'_>,
    id: &str,
) -> AppResult<Option<OccurrenceRow>> {
    Ok(sqlx::query_as(&format!(
        "{} WHERE o.predecessor_id = ?",
        occurrence_select()
    ))
    .bind(id)
    .fetch_optional(executor)
    .await?)
}

/// Completes a pending occurrence once; repeats return the first result.
pub async fn complete(
    pool: &SqlitePool,
    clock: &dyn crate::clock::Clock,
    owner: &str,
    id: &str,
) -> AppResult<Completion> {
    let definition = definition_of(pool, owner, id).await?;
    let mut tx = pool.begin().await?;
    write_lock(&mut tx).await?;
    let now = clock.now();
    let (_, remaining) = advance(&mut tx, owner, Some(&definition), now, BATCH_TRANSITIONS).await?;
    if remaining {
        tx.commit().await?;
        return Err(catch_up());
    }
    if has_schedule_error(&mut *tx, owner, Some(&definition)).await? {
        tx.commit().await?;
        return Err(schedule_error());
    }
    let row = find(&mut *tx, owner, id).await?.ok_or_else(not_found)?;
    let timezone = row.timezone.as_deref().and_then(schedule::parse_timezone);
    match row.status {
        Status::Completed => {
            let next = successor(&mut *tx, id).await?;
            let next_due_date = match &next {
                Some(next) => next.due_date.clone(),
                None => next_fixed_date(&mut *tx, &row.revision_id).await?,
            };
            tx.commit().await?;
            return Ok(Completion {
                occurrence: row.into(),
                next_occurrence: next.map(Into::into),
                next_due_date,
            });
        }
        Status::NotDone | Status::Cancelled => {
            tx.commit().await?;
            return Err(conflict(
                "occurrence_closed",
                "This task was closed and can no longer be completed",
            ));
        }
        Status::Pending => {}
    }
    let local = timezone.map(|zone| schedule::local_date(now, zone));
    if let (Some(due), Some(today)) = (row.due_date.as_deref(), local) {
        let due = schedule::parse_date(due).ok_or_else(crate::error::internal)?;
        if due > today {
            tx.commit().await?;
            return Err(conflict("not_active", "This task is not due yet"));
        }
    }
    let completed_at = format_instant(now);
    let local_date = row.due_date.as_ref().and(local).map(schedule::format_date);
    sqlx::query(
        "UPDATE task_occurrences SET status = 'completed', completed_at = ?, closed_at = ?, \
         closure_reason = 'completed', completed_local_date = ?, version = version + 1 \
         WHERE id = ? AND owner_id = ? AND status = 'pending'",
    )
    .bind(&completed_at)
    .bind(&completed_at)
    .bind(&local_date)
    .bind(id)
    .bind(owner)
    .execute(&mut *tx)
    .await?;
    let mut next_due_date = None;
    if row.mode == Mode::AfterCompletion {
        let interval = Recurrence::from_parts(row.mode, row.interval_count, row.interval_unit)
            .map(|recurrence| recurrence.interval)
            .ok_or_else(crate::error::internal)?;
        let base = local.ok_or_else(crate::error::internal)?;
        let due = interval.add(base, 1).ok_or_else(|| {
            AppError::new(
                axum::http::StatusCode::UNPROCESSABLE_ENTITY,
                "date_out_of_range",
                "The next date is outside the supported calendar",
            )
        })?;
        let successor_id = uuid::Uuid::new_v4().to_string();
        sqlx::query(
            "INSERT INTO task_occurrences (id, definition_id, revision_id, owner_id, \
             title_snapshot, due_date, status, created_at, predecessor_id) \
             SELECT ?, o.definition_id, o.revision_id, o.owner_id, d.title, ?, 'pending', ?, ? \
             FROM task_occurrences o JOIN task_definitions d ON d.id = o.definition_id \
             WHERE o.id = ?",
        )
        .bind(&successor_id)
        .bind(schedule::format_date(due))
        .bind(&completed_at)
        .bind(id)
        .bind(id)
        .execute(&mut *tx)
        .await?;
        crate::tags::snapshot(&mut tx, owner, &definition, &successor_id).await?;
    } else if row.mode == Mode::Fixed {
        next_due_date = next_fixed_date(&mut *tx, &row.revision_id).await?;
    }
    let occurrence = find(&mut *tx, owner, id).await?.ok_or_else(not_found)?;
    let next = successor(&mut *tx, id).await?;
    if let Some(next) = &next {
        next_due_date = next.due_date.clone();
    }
    tx.commit().await?;
    Ok(Completion {
        occurrence: occurrence.into(),
        next_occurrence: next.map(Into::into),
        next_due_date,
    })
}
