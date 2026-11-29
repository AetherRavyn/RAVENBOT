-- Snapshot explicit provider-hosted web search policy before a run or task
-- starts. NULL keeps pre-policy writes distinguishable until they are backfilled.
ALTER TABLE runs ADD COLUMN hosted_web_search INTEGER;
ALTER TABLE agent_tasks ADD COLUMN hosted_web_search INTEGER;

UPDATE runs SET hosted_web_search = 0 WHERE hosted_web_search IS NULL;
UPDATE agent_tasks SET hosted_web_search = 0 WHERE hosted_web_search IS NULL;
