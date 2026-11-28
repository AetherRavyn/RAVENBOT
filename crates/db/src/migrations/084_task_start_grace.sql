-- A human-started task stays queued briefly so the confirmation Undo can win
-- the race against the scheduler. NULL preserves immediate agent-task starts.
ALTER TABLE agent_tasks ADD COLUMN not_before TEXT;
ALTER TABLE agent_tasks ADD COLUMN request_fingerprint TEXT;

CREATE INDEX IF NOT EXISTS idx_agent_tasks_ready
    ON agent_tasks(state, not_before, created_at);
