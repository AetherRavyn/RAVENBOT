-- Person-organized fleet sections and cross-group membership.
--
-- Built-in Pinned/Waiting/Hidden/Agents remain derived groups. Custom sections
-- have their own member order so arranging the sidebar does not rewrite the
-- office roster's global bot order. Hidden/Pinned are overlays; deleting a
-- section clears membership so its agents return to their normal group.
CREATE TABLE IF NOT EXISTS sidebar_sections (
    id TEXT PRIMARY KEY NOT NULL,
    name TEXT NOT NULL,
    position INTEGER NOT NULL DEFAULT 0,
    collapsed INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL
);

CREATE UNIQUE INDEX IF NOT EXISTS idx_sidebar_sections_name_nocase
    ON sidebar_sections(name COLLATE NOCASE);
CREATE INDEX IF NOT EXISTS idx_sidebar_sections_position
    ON sidebar_sections(position, created_at);

ALTER TABLE bot_contacts ADD COLUMN section_id TEXT REFERENCES sidebar_sections(id) ON DELETE SET NULL;
ALTER TABLE bot_contacts ADD COLUMN section_sort_order INTEGER NOT NULL DEFAULT 0;

CREATE INDEX IF NOT EXISTS idx_bot_contacts_section
    ON bot_contacts(section_id, section_sort_order, bot_id);
