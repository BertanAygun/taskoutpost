-- ADR 10 / ADR 13: task definitions, schedule revisions, and dated occurrences.
ALTER TABLE users ADD COLUMN timezone TEXT
    CHECK (timezone IS NULL OR length(timezone) BETWEEN 1 AND 64);

CREATE TABLE task_definitions (
    id TEXT PRIMARY KEY,
    owner_id TEXT NOT NULL REFERENCES users(id),
    title TEXT NOT NULL CHECK (length(title) BETWEEN 1 AND 500),
    state TEXT NOT NULL DEFAULT 'active' CHECK (state IN ('active', 'archived')),
    version INTEGER NOT NULL DEFAULT 1 CHECK (version >= 1),
    created_at TEXT NOT NULL,
    archived_at TEXT,
    CHECK ((state = 'archived') = (archived_at IS NOT NULL)),
    UNIQUE (id, owner_id)
);
CREATE INDEX task_definitions_owner ON task_definitions(owner_id, state);

CREATE TABLE schedule_revisions (
    id TEXT PRIMARY KEY,
    definition_id TEXT NOT NULL,
    owner_id TEXT NOT NULL,
    effective_from TEXT CHECK (effective_from IS NULL OR date(effective_from) IS effective_from),
    effective_until TEXT CHECK (effective_until IS NULL OR date(effective_until) IS effective_until),
    mode TEXT NOT NULL CHECK (mode IN ('once', 'fixed', 'after_completion')),
    anchor_date TEXT CHECK (anchor_date IS NULL OR date(anchor_date) IS anchor_date),
    timezone TEXT CHECK (timezone IS NULL OR length(timezone) BETWEEN 1 AND 64),
    interval_count INTEGER CHECK (interval_count IS NULL OR interval_count BETWEEN 1 AND 1000),
    interval_unit TEXT CHECK (interval_unit IS NULL OR interval_unit IN ('day', 'week', 'month', 'year')),
    next_index INTEGER NOT NULL DEFAULT 1 CHECK (next_index >= 1),
    generation_state TEXT NOT NULL DEFAULT 'ready' CHECK (generation_state IN ('ready', 'error')),
    error_code TEXT,
    created_at TEXT NOT NULL,
    CHECK ((mode = 'once') = (interval_count IS NULL)),
    CHECK ((interval_count IS NULL) = (interval_unit IS NULL)),
    CHECK ((anchor_date IS NULL) = (timezone IS NULL)),
    CHECK (mode = 'once' OR anchor_date IS NOT NULL),
    CHECK ((generation_state = 'error') = (error_code IS NOT NULL)),
    UNIQUE (id, definition_id, owner_id),
    FOREIGN KEY (definition_id, owner_id) REFERENCES task_definitions(id, owner_id)
);
CREATE UNIQUE INDEX schedule_revisions_open
    ON schedule_revisions(definition_id) WHERE effective_until IS NULL;
CREATE INDEX schedule_revisions_owner_mode ON schedule_revisions(owner_id, mode);

CREATE TABLE task_occurrences (
    id TEXT PRIMARY KEY,
    definition_id TEXT NOT NULL,
    revision_id TEXT NOT NULL,
    owner_id TEXT NOT NULL,
    title_snapshot TEXT NOT NULL CHECK (length(title_snapshot) BETWEEN 1 AND 500),
    due_date TEXT CHECK (due_date IS NULL OR date(due_date) IS due_date),
    status TEXT NOT NULL CHECK (status IN ('pending', 'completed', 'not_done', 'cancelled')),
    created_at TEXT NOT NULL,
    completed_at TEXT,
    completed_local_date TEXT
        CHECK (completed_local_date IS NULL OR date(completed_local_date) IS completed_local_date),
    closed_at TEXT,
    closure_reason TEXT
        CHECK (closure_reason IS NULL OR closure_reason IN ('completed', 'superseded', 'cancelled')),
    superseded_by_id TEXT REFERENCES task_occurrences(id) DEFERRABLE INITIALLY DEFERRED,
    predecessor_id TEXT REFERENCES task_occurrences(id) DEFERRABLE INITIALLY DEFERRED,
    version INTEGER NOT NULL DEFAULT 1 CHECK (version >= 1),
    CHECK (
        (status = 'pending' AND completed_at IS NULL AND completed_local_date IS NULL
            AND closed_at IS NULL AND closure_reason IS NULL AND superseded_by_id IS NULL)
        OR (status = 'completed' AND completed_at IS NOT NULL AND closed_at = completed_at
            AND closure_reason = 'completed' AND superseded_by_id IS NULL
            AND (due_date IS NULL) = (completed_local_date IS NULL))
        OR (status = 'not_done' AND completed_at IS NULL AND completed_local_date IS NULL
            AND closed_at IS NOT NULL AND closure_reason = 'superseded'
            AND superseded_by_id IS NOT NULL)
        OR (status = 'cancelled' AND completed_at IS NULL AND completed_local_date IS NULL
            AND closed_at IS NOT NULL AND closure_reason = 'cancelled')
    ),
    UNIQUE (id, definition_id, owner_id),
    FOREIGN KEY (revision_id, definition_id, owner_id)
        REFERENCES schedule_revisions(id, definition_id, owner_id)
);
CREATE UNIQUE INDEX task_occurrences_definition_date
    ON task_occurrences(definition_id, due_date)
    WHERE status <> 'cancelled' AND due_date IS NOT NULL;
CREATE UNIQUE INDEX task_occurrences_definition_undated
    ON task_occurrences(definition_id) WHERE due_date IS NULL;
CREATE UNIQUE INDEX task_occurrences_predecessor
    ON task_occurrences(predecessor_id) WHERE predecessor_id IS NOT NULL;
CREATE UNIQUE INDEX task_occurrences_one_pending
    ON task_occurrences(definition_id) WHERE status = 'pending';
CREATE INDEX task_occurrences_owner_status_due
    ON task_occurrences(owner_id, status, due_date, id);
CREATE INDEX task_occurrences_owner_closed
    ON task_occurrences(owner_id, closed_at DESC, id);

CREATE TABLE mutation_receipts (
    owner_id TEXT NOT NULL REFERENCES users(id),
    operation TEXT NOT NULL CHECK (operation IN ('create_task')),
    idempotency_key TEXT NOT NULL,
    request_hash TEXT NOT NULL,
    resource_id TEXT NOT NULL,
    created_at TEXT NOT NULL,
    expires_at TEXT NOT NULL,
    PRIMARY KEY (owner_id, operation, idempotency_key)
);
CREATE INDEX mutation_receipts_expiry ON mutation_receipts(expires_at);

-- Preserve every v0.1 task as an undated one-time definition and occurrence.
CREATE TEMP TABLE legacy_ids AS
SELECT id AS task_id, lower(hex(randomblob(16))) AS d, lower(hex(randomblob(16))) AS r
FROM tasks;

UPDATE legacy_ids SET
    d = substr(d, 1, 8) || '-' || substr(d, 9, 4) || '-4' || substr(d, 13, 3) || '-'
        || substr('89ab', 1 + (abs(random()) % 4), 1) || substr(d, 17, 3) || '-' || substr(d, 21, 12),
    r = substr(r, 1, 8) || '-' || substr(r, 9, 4) || '-4' || substr(r, 13, 3) || '-'
        || substr('89ab', 1 + (abs(random()) % 4), 1) || substr(r, 17, 3) || '-' || substr(r, 21, 12);

INSERT INTO task_definitions (id, owner_id, title, created_at)
SELECT legacy_ids.d, tasks.owner_id, tasks.title, tasks.created_at
FROM tasks JOIN legacy_ids ON legacy_ids.task_id = tasks.id;

INSERT INTO schedule_revisions (id, definition_id, owner_id, mode, created_at)
SELECT legacy_ids.r, legacy_ids.d, tasks.owner_id, 'once', tasks.created_at
FROM tasks JOIN legacy_ids ON legacy_ids.task_id = tasks.id;

INSERT INTO task_occurrences (
    id, definition_id, revision_id, owner_id, title_snapshot, due_date, status,
    created_at, completed_at, closed_at, closure_reason
)
SELECT tasks.id, legacy_ids.d, legacy_ids.r, tasks.owner_id, tasks.title, NULL,
    CASE WHEN tasks.completed_at IS NULL THEN 'pending' ELSE 'completed' END,
    tasks.created_at, tasks.completed_at, tasks.completed_at,
    CASE WHEN tasks.completed_at IS NULL THEN NULL ELSE 'completed' END
FROM tasks JOIN legacy_ids ON legacy_ids.task_id = tasks.id;

DROP TABLE legacy_ids;
DROP TABLE tasks;
