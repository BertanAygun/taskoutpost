use serde::Serialize;
use sqlx::{FromRow, Sqlite, Transaction};

use crate::error::AppResult;

/// SQL expression listing an occurrence's tag snapshot, space-separated. Tag
/// names cannot contain whitespace (ADR 17).
pub const OCCURRENCE_TAGS: &str = "(SELECT group_concat(t.name, ' ') FROM task_occurrence_tags ot \
    JOIN tags t ON t.id = ot.tag_id AND t.owner_id = ot.owner_id \
    WHERE ot.occurrence_id = o.id AND ot.owner_id = o.owner_id)";

/// SQL expression listing a definition's tags, space-separated.
pub const DEFINITION_TAGS: &str = "(SELECT group_concat(t.name, ' ') FROM task_definition_tags dt \
    JOIN tags t ON t.id = dt.tag_id AND t.owner_id = dt.owner_id \
    WHERE dt.definition_id = d.id AND dt.owner_id = d.owner_id)";

/// SQL condition, with two `tag` bindings, that keeps occurrences whose
/// snapshot contains the tag, or every occurrence when the tag is NULL.
pub const OCCURRENCE_HAS_TAG: &str = "(? IS NULL OR EXISTS (SELECT 1 FROM task_occurrence_tags ot \
    JOIN tags t ON t.id = ot.tag_id AND t.owner_id = ot.owner_id \
    WHERE ot.occurrence_id = o.id AND ot.owner_id = o.owner_id AND t.name = ?))";

/// Splits a concatenated tag column into sorted names.
pub fn split(value: Option<String>) -> Vec<String> {
    let mut tags: Vec<String> = value
        .as_deref()
        .unwrap_or_default()
        .split(' ')
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect();
    tags.sort();
    tags
}

/// Creates missing owner tags and attaches them to a new definition.
pub async fn attach_to_definition(
    tx: &mut Transaction<'_, Sqlite>,
    owner: &str,
    definition: &str,
    names: &[String],
    stamp: &str,
) -> AppResult<()> {
    for name in names {
        sqlx::query(
            "INSERT INTO tags (id, owner_id, name, created_at) VALUES (?, ?, ?, ?) \
             ON CONFLICT (owner_id, name) DO NOTHING",
        )
        .bind(uuid::Uuid::new_v4().to_string())
        .bind(owner)
        .bind(name)
        .bind(stamp)
        .execute(&mut **tx)
        .await?;
        sqlx::query(
            "INSERT INTO task_definition_tags (definition_id, owner_id, tag_id) \
             SELECT ?, owner_id, id FROM tags WHERE owner_id = ? AND name = ?",
        )
        .bind(definition)
        .bind(owner)
        .bind(name)
        .execute(&mut **tx)
        .await?;
    }
    Ok(())
}

/// Copies the definition's current tags onto a newly inserted occurrence.
pub async fn snapshot(
    tx: &mut Transaction<'_, Sqlite>,
    owner: &str,
    definition: &str,
    occurrence: &str,
) -> AppResult<()> {
    sqlx::query(
        "INSERT INTO task_occurrence_tags (occurrence_id, owner_id, tag_id) \
         SELECT ?, owner_id, tag_id FROM task_definition_tags \
         WHERE definition_id = ? AND owner_id = ?",
    )
    .bind(occurrence)
    .bind(definition)
    .bind(owner)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

#[derive(Serialize, FromRow)]
pub struct TagSummary {
    name: String,
    pending: i64,
}

#[derive(Serialize)]
pub struct TagList {
    items: Vec<TagSummary>,
}

/// Tags on at least one of the owner's occurrences, with pending counts.
pub async fn list(executor: impl sqlx::SqliteExecutor<'_>, owner: &str) -> AppResult<TagList> {
    let items = sqlx::query_as(
        "SELECT t.name, COALESCE(SUM(o.status = 'pending'), 0) AS pending FROM tags t \
         JOIN task_occurrence_tags ot ON ot.tag_id = t.id AND ot.owner_id = t.owner_id \
         JOIN task_occurrences o ON o.id = ot.occurrence_id AND o.owner_id = ot.owner_id \
         WHERE t.owner_id = ? GROUP BY t.id, t.name ORDER BY t.name",
    )
    .bind(owner)
    .fetch_all(executor)
    .await?;
    Ok(TagList { items })
}
