-- Thread fork lineage. Version 89
-- The thread a fork was copied from, if any. Nullable: every pre-existing
-- thread (and every thread created by a non-fork path) has no parent.
ALTER TABLE threads ADD COLUMN forked_from_id TEXT;

CREATE INDEX IF NOT EXISTS idx_threads_forked_from
    ON threads(forked_from_id);
