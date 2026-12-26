-- Copying the whole server to another disk (ADR 0012).

-- One row, like `deployment`: a server has one backup.
CREATE TABLE server_backup_settings (
    only_row boolean PRIMARY KEY DEFAULT TRUE CHECK (only_row),
    enabled boolean NOT NULL DEFAULT FALSE,
    -- When it runs each day, in minutes after midnight UTC.
    minute_utc integer NOT NULL DEFAULT 180 CHECK (minute_utc BETWEEN 0 AND 1439),
    keep_days integer NOT NULL DEFAULT 30 CHECK (keep_days BETWEEN 1 AND 3650),
    -- The mark of the backup folder in use, so that an empty mount point
    -- is not taken for the disk that should be there.
    destination uuid
);
INSERT INTO server_backup_settings (only_row) VALUES (TRUE);

-- What happened, for the owner to see. Not part of a backup itself.
CREATE TABLE server_backup_runs (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    started_at timestamptz NOT NULL DEFAULT now(),
    finished_at timestamptz,
    -- 'done' means every file was copied and the database was loaded into
    -- an empty one. 'problems' is a backup with something wrong in it.
    state text NOT NULL DEFAULT 'running'
        CHECK (state IN ('running', 'done', 'problems', 'failed', 'interrupted')),
    files bigint NOT NULL DEFAULT 0,
    bytes bigint NOT NULL DEFAULT 0,
    copied_files bigint NOT NULL DEFAULT 0,
    copied_bytes bigint NOT NULL DEFAULT 0,
    gone_files bigint NOT NULL DEFAULT 0,
    left_out bigint NOT NULL DEFAULT 0,
    checked_files bigint NOT NULL DEFAULT 0,
    unchecked_files bigint NOT NULL DEFAULT 0,
    records bigint NOT NULL DEFAULT 0,
    problem_count bigint NOT NULL DEFAULT 0,
    problems text[] NOT NULL DEFAULT '{}',
    -- Why it failed, in words, and a name for it where there is something
    -- the owner can answer.
    error text,
    error_kind text
);

-- Query shape: the latest run, and the latest good one.
CREATE INDEX server_backup_runs_by_time ON server_backup_runs (started_at DESC);
