-- ADR 17: per-owner hashtag tags, definition tags, and per-occurrence snapshots.
CREATE TABLE tags (
    id TEXT PRIMARY KEY,
    owner_id TEXT NOT NULL REFERENCES users(id),
    name TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 50 AND name = lower(name)),
    created_at TEXT NOT NULL,
    UNIQUE (owner_id, name),
    UNIQUE (id, owner_id)
);

CREATE TABLE task_definition_tags (
    definition_id TEXT NOT NULL,
    owner_id TEXT NOT NULL,
    tag_id TEXT NOT NULL,
    PRIMARY KEY (definition_id, tag_id),
    FOREIGN KEY (definition_id, owner_id) REFERENCES task_definitions(id, owner_id),
    FOREIGN KEY (tag_id, owner_id) REFERENCES tags(id, owner_id)
);

CREATE UNIQUE INDEX task_occurrences_id_owner ON task_occurrences(id, owner_id);

CREATE TABLE task_occurrence_tags (
    occurrence_id TEXT NOT NULL,
    owner_id TEXT NOT NULL,
    tag_id TEXT NOT NULL,
    PRIMARY KEY (occurrence_id, tag_id),
    FOREIGN KEY (occurrence_id, owner_id) REFERENCES task_occurrences(id, owner_id),
    FOREIGN KEY (tag_id, owner_id) REFERENCES tags(id, owner_id)
);
CREATE INDEX task_occurrence_tags_tag ON task_occurrence_tags(tag_id, occurrence_id);
