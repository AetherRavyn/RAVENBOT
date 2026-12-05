-- DEF-04/DEF-05: chat approval attribution + pairing attempt caps.
-- Version 88

-- Who decided an approval. Chat adapters persist the platform sender
-- identity here (e.g. "telegram:7 (Ada Lovelace)"); older rows and surfaces
-- without a sender identity keep NULL.
ALTER TABLE approvals ADD COLUMN decided_by TEXT;

-- Failed guessing attempts against the currently live pairing code for each
-- chat provider. consume_pairing increments the live row on a miss and burns
-- it (used_at = now) once the count reaches the cap, so a 6-digit code gets
-- at most a handful of guesses in its TTL instead of one per message an
-- attacker can send. DEFAULT 0 keeps pre-existing rows valid.
ALTER TABLE telegram_pairings ADD COLUMN failed_attempts INTEGER NOT NULL DEFAULT 0;
ALTER TABLE slack_pairings ADD COLUMN failed_attempts INTEGER NOT NULL DEFAULT 0;
ALTER TABLE discord_pairings ADD COLUMN failed_attempts INTEGER NOT NULL DEFAULT 0;
ALTER TABLE whatsapp_pairings ADD COLUMN failed_attempts INTEGER NOT NULL DEFAULT 0;
ALTER TABLE teams_pairings ADD COLUMN failed_attempts INTEGER NOT NULL DEFAULT 0;
