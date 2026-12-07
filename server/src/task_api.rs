use axum::{
    Json,
    extract::{Path, Query, State, rejection::QueryRejection},
    http::{HeaderMap, StatusCode},
};
use chrono::{Days, NaiveDate};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};

use crate::{
    AppState, auth,
    error::{AppError, AppResult, invalid},
    http::validate_text,
    models::{User, format_instant},
    occurrences::{self, Completion, Occurrence, OccurrenceRow, conflict, occurrence_select},
    parser::{self, DateSpec, MAX_TAGS, ParseError},
    schedule::{self, Mode, Recurrence, RecurringMode},
    tags,
};

const RECEIPT_DAYS: i64 = 30;
const PREVIEW_DATES: usize = 5;

fn bad_request(code: &'static str, message: &'static str) -> AppError {
    AppError::new(StatusCode::BAD_REQUEST, code, message)
}

fn timezone_required() -> AppError {
    conflict(
        "timezone_required",
        "Confirm your timezone in Profile before scheduling tasks",
    )
}

fn profile_timezone(user: &User) -> Option<Tz> {
    user.timezone.as_deref().and_then(schedule::parse_timezone)
}

fn title(value: &str) -> AppResult<String> {
    validate_text(value, 500, "Title must contain 1 to 500 characters")
}

fn interval_valid(recurrence: Option<Recurrence>) -> AppResult<()> {
    if recurrence.is_some_and(|value| !value.interval.is_valid()) {
        return Err(bad_request(
            "invalid_interval",
            "Intervals must be between 1 and 1000",
        ));
    }
    Ok(())
}

fn invalid_tag() -> AppError {
    bad_request(
        "invalid_tag",
        "Tags start with a letter and contain only letters, digits, _ or -, up to 50 characters",
    )
}

fn too_many_tags() -> AppError {
    bad_request("too_many_tags", "A task can have at most 10 tags")
}

/// Lowercases, validates, sorts, and deduplicates tag names given without `#`.
fn normalize_tags(names: &[String]) -> AppResult<Vec<String>> {
    let mut normalized = names
        .iter()
        .map(|name| parser::normalize_tag(name).ok_or_else(invalid_tag))
        .collect::<AppResult<Vec<_>>>()?;
    normalized.sort();
    normalized.dedup();
    if normalized.len() > MAX_TAGS {
        return Err(too_many_tags());
    }
    Ok(normalized)
}

fn out_of_range() -> AppError {
    bad_request(
        "date_out_of_range",
        "The schedule goes beyond the supported calendar",
    )
}

/// Scheduled dates shown before confirmation. Completion-relative dates after
/// the first assume each task is completed on its due date.
fn upcoming_dates(due: NaiveDate, recurrence: Option<Recurrence>) -> AppResult<Vec<PreviewDate>> {
    let mut dates = vec![PreviewDate {
        date: schedule::format_date(due),
        conditional: false,
    }];
    let Some(recurrence) = recurrence else {
        return Ok(dates);
    };
    let mut previous = due;
    for index in 1..PREVIEW_DATES {
        let next = match recurrence.mode {
            RecurringMode::Fixed => recurrence.interval.add(due, index as u32),
            RecurringMode::AfterCompletion => recurrence.interval.add(previous, 1),
        };
        let Some(next) = next else {
            if index == 1 {
                return Err(out_of_range());
            }
            break;
        };
        previous = next;
        dates.push(PreviewDate {
            date: schedule::format_date(next),
            conditional: recurrence.mode == RecurringMode::AfterCompletion,
        });
    }
    Ok(dates)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreviewRequest {
    text: String,
}

#[derive(Serialize)]
pub struct PreviewDate {
    date: String,
    conditional: bool,
}

#[derive(Serialize)]
pub struct Preview {
    title: String,
    due_date: String,
    recurrence: Option<Recurrence>,
    timezone: String,
    today: String,
    warnings: Vec<&'static str>,
    dates: Vec<PreviewDate>,
    tags: Vec<String>,
}

pub async fn preview(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<PreviewRequest>,
) -> AppResult<Json<Preview>> {
    let session = auth::mutation(&state, &headers).await?;
    let timezone = profile_timezone(&session.user).ok_or_else(timezone_required)?;
    let text = validate_text(&request.text, 1000, "Enter a task of up to 1000 characters")?;
    let parsed = parser::parse(&text).map_err(|error| match error {
        ParseError::EmptyTitle => invalid("Title must contain 1 to 500 characters"),
        ParseError::Unsupported => bad_request(
            "unsupported_schedule",
            "Use \"every N days|weeks|months|years\" or \"every! N ...\" at the end, \
             or put the title in double quotes",
        ),
        ParseError::InvalidDate => {
            bad_request("invalid_date", "Dates must be valid YYYY-MM-DD dates")
        }
        ParseError::InvalidInterval => {
            bad_request("invalid_interval", "Intervals must be between 1 and 1000")
        }
        ParseError::InvalidTag => invalid_tag(),
        ParseError::TooManyTags => too_many_tags(),
    })?;
    let title = title(&parsed.title)?;
    let today = schedule::local_date(state.clock.now(), timezone);
    let mut warnings = Vec::new();
    let due = match parsed.date {
        DateSpec::Omitted => {
            warnings.push("due_date_defaulted_to_today");
            today
        }
        DateSpec::Today => today,
        DateSpec::Tomorrow => today
            .checked_add_days(Days::new(1))
            .ok_or_else(out_of_range)?,
        DateSpec::On(date) => date,
    };
    if due < today {
        return Err(due_date_in_past());
    }
    Ok(Json(Preview {
        dates: upcoming_dates(due, parsed.recurrence)?,
        title,
        due_date: schedule::format_date(due),
        recurrence: parsed.recurrence,
        timezone: timezone.name().to_owned(),
        today: schedule::format_date(today),
        warnings,
        tags: parsed.tags,
    }))
}

fn due_date_in_past() -> AppError {
    bad_request("due_date_in_past", "The due date cannot be in the past")
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct NewDefinition {
    title: String,
    due_date: String,
    timezone: String,
    recurrence: Option<Recurrence>,
    // Omitted when empty so untagged requests hash as before ADR 17.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    tags: Vec<String>,
}

#[derive(Serialize, sqlx::FromRow)]
pub struct DefinitionRow {
    id: String,
    title: String,
    created_at: String,
    timezone: Option<String>,
    mode: Mode,
    interval_count: Option<i64>,
    interval_unit: Option<schedule::Unit>,
    tags: Option<String>,
}

#[derive(Serialize)]
pub struct Definition {
    id: String,
    title: String,
    created_at: String,
    timezone: Option<String>,
    recurrence: Option<Recurrence>,
    tags: Vec<String>,
}

impl From<DefinitionRow> for Definition {
    fn from(row: DefinitionRow) -> Self {
        Self {
            recurrence: Recurrence::from_parts(row.mode, row.interval_count, row.interval_unit),
            tags: tags::split(row.tags),
            id: row.id,
            title: row.title,
            created_at: row.created_at,
            timezone: row.timezone,
        }
    }
}

#[derive(Serialize)]
pub struct Created {
    definition: Definition,
    occurrence: Occurrence,
}

async fn created(
    executor: &mut sqlx::SqliteConnection,
    owner: &str,
    definition: &str,
) -> AppResult<Created> {
    let definition_row: DefinitionRow = sqlx::query_as(&format!(
        "SELECT d.id, d.title, d.created_at, r.timezone, r.mode, r.interval_count, \
         r.interval_unit, {} AS tags FROM task_definitions d JOIN schedule_revisions r \
         ON r.definition_id = d.id AND r.effective_until IS NULL \
         WHERE d.id = ? AND d.owner_id = ?",
        tags::DEFINITION_TAGS
    ))
    .bind(definition)
    .bind(owner)
    .fetch_one(&mut *executor)
    .await?;
    let occurrence: OccurrenceRow = sqlx::query_as(&format!(
        "{} WHERE o.definition_id = ? AND o.owner_id = ? AND o.predecessor_id IS NULL",
        occurrence_select()
    ))
    .bind(definition)
    .bind(owner)
    .fetch_one(&mut *executor)
    .await?;
    Ok(Created {
        definition: definition_row.into(),
        occurrence: occurrence.into(),
    })
}

pub async fn create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<NewDefinition>,
) -> AppResult<(StatusCode, Json<Created>)> {
    let session = auth::mutation(&state, &headers).await?;
    let key = headers
        .get("idempotency-key")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| uuid::Uuid::parse_str(value).ok())
        .map(|value| value.to_string())
        .ok_or_else(|| {
            bad_request(
                "idempotency_key_required",
                "An Idempotency-Key UUID header is required",
            )
        })?;
    let request = NewDefinition {
        title: title(&request.title)?,
        tags: normalize_tags(&request.tags)?,
        ..request
    };
    let due = schedule::parse_date(&request.due_date)
        .ok_or_else(|| bad_request("invalid_date", "Dates must be valid YYYY-MM-DD dates"))?;
    interval_valid(request.recurrence)?;
    let request_hash =
        auth::hash(&serde_json::to_string(&request).map_err(|_| crate::error::internal())?);
    let owner = session.user.id.as_str();

    let mut tx = state.pool.begin().await?;
    occurrences::write_lock(&mut tx).await?;
    let now = state.clock.now();
    let stamp = format_instant(now);
    sqlx::query("DELETE FROM mutation_receipts WHERE expires_at <= ?")
        .bind(&stamp)
        .execute(&mut *tx)
        .await?;
    let receipt: Option<(String, String)> = sqlx::query_as(
        "SELECT request_hash, resource_id FROM mutation_receipts \
         WHERE owner_id = ? AND operation = 'create_task' AND idempotency_key = ?",
    )
    .bind(owner)
    .bind(&key)
    .fetch_optional(&mut *tx)
    .await?;
    if let Some((hash, resource)) = receipt {
        if hash != request_hash {
            return Err(conflict(
                "idempotency_conflict",
                "This Idempotency-Key was already used for a different task",
            ));
        }
        let result = created(&mut tx, owner, &resource).await?;
        tx.commit().await?;
        return Ok((StatusCode::CREATED, Json(result)));
    }

    // Read the profile timezone inside the transaction so a concurrent change
    // cannot be missed.
    let current: Option<String> = sqlx::query_scalar("SELECT timezone FROM users WHERE id = ?")
        .bind(owner)
        .fetch_one(&mut *tx)
        .await?;
    let current = current.ok_or_else(timezone_required)?;
    if current != request.timezone {
        return Err(conflict(
            "timezone_changed",
            "Your timezone changed; preview the task again",
        ));
    }
    let timezone = schedule::parse_timezone(&current).ok_or_else(timezone_required)?;
    if due < schedule::local_date(now, timezone) {
        return Err(due_date_in_past());
    }
    upcoming_dates(due, request.recurrence)?;

    let definition = uuid::Uuid::new_v4().to_string();
    let revision = uuid::Uuid::new_v4().to_string();
    let due_text = schedule::format_date(due);
    sqlx::query(
        "INSERT INTO task_definitions (id, owner_id, title, created_at) VALUES (?, ?, ?, ?)",
    )
    .bind(&definition)
    .bind(owner)
    .bind(&request.title)
    .bind(&stamp)
    .execute(&mut *tx)
    .await?;
    let mode = request
        .recurrence
        .map_or(Mode::Once, |value| value.mode.into());
    sqlx::query(
        "INSERT INTO schedule_revisions (id, definition_id, owner_id, effective_from, mode, \
         anchor_date, timezone, interval_count, interval_unit, created_at) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&revision)
    .bind(&definition)
    .bind(owner)
    .bind(&due_text)
    .bind(mode)
    .bind(&due_text)
    .bind(&current)
    .bind(request.recurrence.map(|value| value.interval.count))
    .bind(request.recurrence.map(|value| value.interval.unit))
    .bind(&stamp)
    .execute(&mut *tx)
    .await?;
    tags::attach_to_definition(&mut tx, owner, &definition, &request.tags, &stamp).await?;
    let occurrence = uuid::Uuid::new_v4().to_string();
    sqlx::query(
        "INSERT INTO task_occurrences (id, definition_id, revision_id, owner_id, title_snapshot, \
         due_date, status, created_at) VALUES (?, ?, ?, ?, ?, ?, 'pending', ?)",
    )
    .bind(&occurrence)
    .bind(&definition)
    .bind(&revision)
    .bind(owner)
    .bind(&request.title)
    .bind(&due_text)
    .bind(&stamp)
    .execute(&mut *tx)
    .await?;
    tags::snapshot(&mut tx, owner, &definition, &occurrence).await?;
    sqlx::query(
        "INSERT INTO mutation_receipts (owner_id, operation, idempotency_key, request_hash, \
         resource_id, created_at, expires_at) VALUES (?, 'create_task', ?, ?, ?, ?, ?)",
    )
    .bind(owner)
    .bind(&key)
    .bind(&request_hash)
    .bind(&definition)
    .bind(&stamp)
    .bind(format_instant(now + chrono::Duration::days(RECEIPT_DAYS)))
    .execute(&mut *tx)
    .await?;
    let result = created(&mut tx, owner, &definition).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(result)))
}

#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum View {
    Today,
    Overdue,
    Upcoming,
    History,
    Undated,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ListQuery {
    view: View,
    limit: Option<u32>,
    tag: Option<String>,
}

#[derive(Serialize)]
pub struct OccurrenceList {
    items: Vec<Occurrence>,
    today: Option<String>,
    timezone: Option<String>,
    as_of: String,
}

pub async fn list(
    State(state): State<AppState>,
    headers: HeaderMap,
    query: Result<Query<ListQuery>, QueryRejection>,
) -> AppResult<Json<OccurrenceList>> {
    let session = auth::session(&state, &headers).await?;
    let Query(query) =
        query.map_err(|_| invalid("view must be today, overdue, upcoming, history, or undated"))?;
    let limit = query.limit.unwrap_or(50);
    if !(1..=100).contains(&limit) {
        return Err(invalid("limit must be between 1 and 100"));
    }
    let tag = query
        .tag
        .as_deref()
        .map(|name| parser::normalize_tag(name).ok_or_else(invalid_tag))
        .transpose()?;
    let owner = session.user.id.as_str();
    occurrences::reconcile(&state.pool, state.clock.as_ref(), owner, None).await?;
    let now = state.clock.now();
    let timezone = profile_timezone(&session.user);
    let today = timezone.map(|zone| schedule::format_date(schedule::local_date(now, zone)));
    const DATED: &str = "ORDER BY o.due_date, o.created_at, o.id";
    let (condition, order) = match (query.view, &today) {
        (View::Today, Some(_)) => ("o.status = 'pending' AND o.due_date = ?", DATED),
        (View::Overdue, Some(_)) => ("o.status = 'pending' AND o.due_date < ?", DATED),
        (View::Upcoming, Some(_)) => ("o.status = 'pending' AND o.due_date > ?", DATED),
        (View::History, _) => (
            "o.status <> 'pending'",
            "ORDER BY o.closed_at DESC, o.id LIMIT ?",
        ),
        (View::Undated, _) => (
            "o.status = 'pending' AND o.due_date IS NULL",
            "ORDER BY o.created_at DESC, o.id",
        ),
        // Dated views need a confirmed timezone to know which day is today.
        (_, None) => ("0", ""),
    };
    let sql = format!(
        "{} WHERE o.owner_id = ? AND {} AND {condition} {order}",
        occurrence_select(),
        tags::OCCURRENCE_HAS_TAG
    );
    let mut rows = sqlx::query_as::<_, OccurrenceRow>(&sql)
        .bind(owner)
        .bind(tag.clone())
        .bind(tag);
    match query.view {
        View::History => rows = rows.bind(limit),
        View::Undated => {}
        _ => {
            if let Some(today) = &today {
                rows = rows.bind(today.clone());
            }
        }
    }
    let rows = rows.fetch_all(&state.pool).await?;
    Ok(Json(OccurrenceList {
        items: rows.into_iter().map(Into::into).collect(),
        today,
        timezone: timezone.map(|zone| zone.name().to_owned()),
        as_of: format_instant(now),
    }))
}

pub async fn get(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> AppResult<Json<Occurrence>> {
    let session = auth::session(&state, &headers).await?;
    let owner = session.user.id.as_str();
    let definition = occurrences::definition_of(&state.pool, owner, &id).await?;
    occurrences::reconcile(&state.pool, state.clock.as_ref(), owner, Some(&definition)).await?;
    let row = occurrences::find(&state.pool, owner, &id)
        .await?
        .ok_or_else(crate::error::internal)?;
    Ok(Json(row.into()))
}

pub async fn list_tags(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> AppResult<Json<tags::TagList>> {
    let session = auth::session(&state, &headers).await?;
    let owner = session.user.id.as_str();
    occurrences::reconcile(&state.pool, state.clock.as_ref(), owner, None).await?;
    Ok(Json(tags::list(&state.pool, owner).await?))
}

pub async fn complete(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> AppResult<Json<Completion>> {
    let session = auth::mutation(&state, &headers).await?;
    Ok(Json(
        occurrences::complete(&state.pool, state.clock.as_ref(), &session.user.id, &id).await?,
    ))
}
