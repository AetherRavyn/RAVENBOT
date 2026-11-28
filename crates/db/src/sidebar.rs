//! Durable custom sidebar sections and agent membership.
//!
//! Built-in groups remain a frontend projection. This module stores only the
//! manual part: named sections, their order/collapse state, and the section a bot
//! belongs to. Moving a bot updates pinned/hidden/section membership atomically.

use chrono::Utc;
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;
use uuid::Uuid;

use crate::queries::BotContactQueries;

pub const MAX_SIDEBAR_SECTIONS: usize = 20;
pub const MAX_SECTION_NAME: usize = 40;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SidebarSection {
    pub id: Uuid,
    pub name: String,
    pub position: i64,
    pub collapsed: bool,
}

#[derive(Debug, Clone, Copy)]
enum GroupTarget {
    Agents,
    Pinned,
    Hidden,
    Custom(Uuid),
}

fn reserved_section_name(name: &str) -> bool {
    ["Pinned", "Waiting", "Hidden", "Agents"]
        .iter()
        .any(|reserved| name.eq_ignore_ascii_case(reserved))
}

pub fn validate_section_name(raw: &str) -> Result<String, String> {
    let name = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() {
        return Err("A section needs a name.".to_string());
    }
    if name.chars().count() > MAX_SECTION_NAME {
        return Err(format!(
            "Section names must be {MAX_SECTION_NAME} characters or fewer."
        ));
    }
    if name.chars().any(char::is_control) {
        return Err("A section name cannot contain control characters.".to_string());
    }
    if reserved_section_name(&name) {
        return Err("That name is reserved for a built-in sidebar group.".to_string());
    }
    Ok(name)
}

pub struct SidebarSectionQueries;

impl SidebarSectionQueries {
    pub async fn list(pool: &SqlitePool) -> Result<Vec<SidebarSection>, String> {
        let rows: Vec<(String, String, i64, i64)> = sqlx::query_as(
            "SELECT id, name, position, collapsed FROM sidebar_sections \
             ORDER BY position ASC, created_at ASC",
        )
        .fetch_all(pool)
        .await
        .map_err(|error| format!("Could not list sidebar sections: {error}"))?;
        Ok(rows
            .into_iter()
            .filter_map(|(id, name, position, collapsed)| {
                Some(SidebarSection {
                    id: Uuid::parse_str(&id).ok()?,
                    name,
                    position,
                    collapsed: collapsed != 0,
                })
            })
            .collect())
    }

    pub async fn create(pool: &SqlitePool, raw_name: &str) -> Result<SidebarSection, String> {
        let name = validate_section_name(raw_name)?;
        let existing = Self::list(pool).await?;
        if existing.len() >= MAX_SIDEBAR_SECTIONS {
            return Err(format!(
                "You can create up to {MAX_SIDEBAR_SECTIONS} sidebar sections."
            ));
        }
        if existing
            .iter()
            .any(|section| section.name.eq_ignore_ascii_case(&name))
        {
            return Err("A sidebar section with that name already exists.".to_string());
        }
        let id = Uuid::new_v4();
        let position = existing.last().map_or(0, |section| section.position + 1);
        let now = Utc::now().to_rfc3339();
        sqlx::query(
            "INSERT INTO sidebar_sections (id, name, position, collapsed, created_at) \
             VALUES (?, ?, ?, 0, ?)",
        )
        .bind(id.to_string())
        .bind(&name)
        .bind(position)
        .bind(now)
        .execute(pool)
        .await
        .map_err(|error| format!("Could not create the sidebar section: {error}"))?;
        Self::get(pool, id)
            .await?
            .ok_or_else(|| "The created sidebar section could not be read back.".to_string())
    }

    pub async fn get(pool: &SqlitePool, id: Uuid) -> Result<Option<SidebarSection>, String> {
        let row: Option<(String, String, i64, i64)> = sqlx::query_as(
            "SELECT id, name, position, collapsed FROM sidebar_sections WHERE id = ?",
        )
        .bind(id.to_string())
        .fetch_optional(pool)
        .await
        .map_err(|error| format!("Could not read the sidebar section: {error}"))?;
        Ok(row.and_then(|(id, name, position, collapsed)| {
            Uuid::parse_str(&id).ok().map(|id| SidebarSection {
                id,
                name,
                position,
                collapsed: collapsed != 0,
            })
        }))
    }

    pub async fn rename(
        pool: &SqlitePool,
        id: Uuid,
        raw_name: &str,
    ) -> Result<Option<SidebarSection>, String> {
        let name = validate_section_name(raw_name)?;
        let duplicate: Option<(String,)> = sqlx::query_as(
            "SELECT id FROM sidebar_sections WHERE name = ? COLLATE NOCASE AND id != ? LIMIT 1",
        )
        .bind(&name)
        .bind(id.to_string())
        .fetch_optional(pool)
        .await
        .map_err(|error| format!("Could not check sidebar section names: {error}"))?;
        if duplicate.is_some() {
            return Err("A sidebar section with that name already exists.".to_string());
        }
        let updated = sqlx::query("UPDATE sidebar_sections SET name = ? WHERE id = ?")
            .bind(name)
            .bind(id.to_string())
            .execute(pool)
            .await
            .map_err(|error| format!("Could not rename the sidebar section: {error}"))?;
        if updated.rows_affected() == 0 {
            return Ok(None);
        }
        Self::get(pool, id).await
    }

    pub async fn delete(pool: &SqlitePool, id: Uuid) -> Result<bool, String> {
        let deleted = sqlx::query("DELETE FROM sidebar_sections WHERE id = ?")
            .bind(id.to_string())
            .execute(pool)
            .await
            .map_err(|error| format!("Could not delete the sidebar section: {error}"))?;
        Ok(deleted.rows_affected() == 1)
    }

    pub async fn set_collapsed(
        pool: &SqlitePool,
        id: Uuid,
        collapsed: bool,
    ) -> Result<bool, String> {
        let updated = sqlx::query("UPDATE sidebar_sections SET collapsed = ? WHERE id = ?")
            .bind(i64::from(collapsed))
            .bind(id.to_string())
            .execute(pool)
            .await
            .map_err(|error| format!("Could not update the sidebar section: {error}"))?;
        Ok(updated.rows_affected() == 1)
    }

    async fn target(pool: &SqlitePool, group: &str) -> Result<GroupTarget, String> {
        match group {
            "agents" => Ok(GroupTarget::Agents),
            "pinned" => Ok(GroupTarget::Pinned),
            "waiting" => Err("Waiting on you is derived and cannot be assigned.".to_string()),
            "hidden" => Ok(GroupTarget::Hidden),
            _ => {
                let Some(raw) = group.strip_prefix("custom:") else {
                    return Err("Unknown sidebar group.".to_string());
                };
                let id = Uuid::parse_str(raw)
                    .map_err(|_| "The custom sidebar section is not valid.".to_string())?;
                if Self::get(pool, id).await?.is_none() {
                    return Err("The custom sidebar section no longer exists.".to_string());
                }
                Ok(GroupTarget::Custom(id))
            }
        }
    }

    /// Apply membership flags without changing order. Waiting is derived and
    /// intentionally cannot be assigned.
    pub async fn set_bot_group(pool: &SqlitePool, bot_id: Uuid, group: &str) -> Result<(), String> {
        let target = Self::target(pool, group).await?;
        BotContactQueries::ensure_rows(pool)
            .await
            .map_err(|error| error.to_string())?;
        let sql = match target {
            GroupTarget::Agents => {
                "UPDATE bot_contacts SET pinned = 0, hidden = 0, section_id = NULL WHERE bot_id = ?"
            }
            GroupTarget::Pinned => {
                "UPDATE bot_contacts SET pinned = 1, hidden = 0 WHERE bot_id = ?"
            }
            GroupTarget::Hidden => "UPDATE bot_contacts SET hidden = 1 WHERE bot_id = ?",
            GroupTarget::Custom(_) => {
                "UPDATE bot_contacts SET pinned = 0, hidden = 0, section_id = ? WHERE bot_id = ?"
            }
        };
        let mut query = sqlx::query(sql);
        if let GroupTarget::Custom(id) = target {
            query = query.bind(id.to_string());
        }
        let updated = query
            .bind(bot_id.to_string())
            .execute(pool)
            .await
            .map_err(|error| format!("Could not move the agent: {error}"))?;
        if updated.rows_affected() == 0 {
            return Err("The agent no longer exists.".to_string());
        }
        Ok(())
    }

    /// Atomically move a bot and place it before an anchor (or append when the
    /// anchor is `None`). Custom sections use their own member order; built-in
    /// groups use the existing global bot order.
    pub async fn move_bot(
        pool: &SqlitePool,
        bot_id: Uuid,
        group: &str,
        before_bot_id: Option<Uuid>,
    ) -> Result<(), String> {
        let target = Self::target(pool, group).await?;
        let before_bot_id = before_bot_id.filter(|id| *id != bot_id);
        let mut transaction = pool
            .begin()
            .await
            .map_err(|error| format!("Could not begin the sidebar move: {error}"))?;
        let bot_exists: Option<(String,)> = sqlx::query_as("SELECT id FROM bots WHERE id = ?")
            .bind(bot_id.to_string())
            .fetch_optional(&mut *transaction)
            .await
            .map_err(|error| format!("Could not read the agent: {error}"))?;
        if bot_exists.is_none() {
            return Err("The agent no longer exists.".to_string());
        }
        let now = Utc::now().to_rfc3339();
        sqlx::query(
            "INSERT OR IGNORE INTO bot_contacts (bot_id, pinned, hidden, last_read_at) \
             VALUES (?, 0, 0, ?)",
        )
        .bind(bot_id.to_string())
        .bind(now)
        .execute(&mut *transaction)
        .await
        .map_err(|error| format!("Could not prepare the agent contact: {error}"))?;

        match target {
            GroupTarget::Agents => {
                sqlx::query(
                    "UPDATE bot_contacts SET pinned = 0, hidden = 0, section_id = NULL, \
                     section_sort_order = 0 WHERE bot_id = ?",
                )
                .bind(bot_id.to_string())
                .execute(&mut *transaction)
                .await
                .map_err(|error| format!("Could not move the agent: {error}"))?;
            }
            GroupTarget::Pinned => {
                sqlx::query("UPDATE bot_contacts SET pinned = 1, hidden = 0 WHERE bot_id = ?")
                    .bind(bot_id.to_string())
                    .execute(&mut *transaction)
                    .await
                    .map_err(|error| format!("Could not pin the agent: {error}"))?;
            }
            GroupTarget::Hidden => {
                sqlx::query("UPDATE bot_contacts SET hidden = 1 WHERE bot_id = ?")
                    .bind(bot_id.to_string())
                    .execute(&mut *transaction)
                    .await
                    .map_err(|error| format!("Could not hide the agent: {error}"))?;
            }
            GroupTarget::Custom(section_id) => {
                sqlx::query(
                    "UPDATE bot_contacts SET pinned = 0, hidden = 0, section_id = ?, \
                     section_sort_order = 0 WHERE bot_id = ?",
                )
                .bind(section_id.to_string())
                .bind(bot_id.to_string())
                .execute(&mut *transaction)
                .await
                .map_err(|error| format!("Could not move the agent: {error}"))?;
                let members: Vec<(String, i64)> = sqlx::query_as(
                    "SELECT bot_id, section_sort_order FROM bot_contacts \
                     WHERE section_id = ? AND bot_id != ? ORDER BY section_sort_order ASC, bot_id ASC",
                )
                .bind(section_id.to_string())
                .bind(bot_id.to_string())
                .fetch_all(&mut *transaction)
                .await
                .map_err(|error| format!("Could not read section order: {error}"))?;
                let mut ids: Vec<String> = members.into_iter().map(|(id, _)| id).collect();
                let insert_at = if let Some(anchor) = before_bot_id {
                    let anchor = anchor.to_string();
                    let Some(index) = ids.iter().position(|id| id == &anchor) else {
                        return Err("The insertion anchor is not in that section.".to_string());
                    };
                    index
                } else {
                    ids.len()
                };
                ids.insert(insert_at, bot_id.to_string());
                for (index, id) in ids.into_iter().enumerate() {
                    sqlx::query("UPDATE bot_contacts SET section_sort_order = ? WHERE bot_id = ?")
                        .bind(index as i64)
                        .bind(id)
                        .execute(&mut *transaction)
                        .await
                        .map_err(|error| format!("Could not save section order: {error}"))?;
                }
            }
        }

        if !matches!(target, GroupTarget::Custom(_)) {
            let rows: Vec<(String,)> =
                sqlx::query_as("SELECT id FROM bots ORDER BY sort_order ASC, updated_at DESC")
                    .fetch_all(&mut *transaction)
                    .await
                    .map_err(|error| format!("Could not read fleet order: {error}"))?;
            let mut ids: Vec<String> = rows.into_iter().map(|(id,)| id).collect();
            ids.retain(|id| id != &bot_id.to_string());
            let insert_at = if let Some(anchor) = before_bot_id {
                let anchor = anchor.to_string();
                let Some(index) = ids.iter().position(|id| id == &anchor) else {
                    return Err("The insertion anchor no longer exists.".to_string());
                };
                index
            } else {
                ids.len()
            };
            ids.insert(insert_at, bot_id.to_string());
            for (index, id) in ids.into_iter().enumerate() {
                sqlx::query("UPDATE bots SET sort_order = ? WHERE id = ?")
                    .bind(index as i64)
                    .bind(id)
                    .execute(&mut *transaction)
                    .await
                    .map_err(|error| format!("Could not save fleet order: {error}"))?;
            }
        }
        transaction
            .commit()
            .await
            .map_err(|error| format!("Could not commit the sidebar move: {error}"))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ravenbot_core::Bot;
    use sqlx::sqlite::SqlitePoolOptions;

    async fn pool() -> SqlitePool {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .expect("pool");
        crate::migrations::run(&pool).await.expect("migrations");
        pool
    }

    async fn bot(pool: &SqlitePool, name: &str) -> Uuid {
        let bot = Bot::new(name, "sidebar test");
        crate::queries::BotQueries::insert(pool, &bot)
            .await
            .expect("bot");
        bot.id
    }

    #[tokio::test]
    async fn sections_create_rename_collapse_and_delete_in_order() {
        let pool = pool().await;
        let first = SidebarSectionQueries::create(&pool, " Research ")
            .await
            .unwrap();
        let second = SidebarSectionQueries::create(&pool, "Launch")
            .await
            .unwrap();
        assert_eq!((first.position, second.position), (0, 1));
        assert_eq!(first.name, "Research");
        let renamed = SidebarSectionQueries::rename(&pool, first.id, "Research Lab")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(renamed.name, "Research Lab");
        assert!(SidebarSectionQueries::set_collapsed(&pool, first.id, true)
            .await
            .unwrap());
        assert!(
            SidebarSectionQueries::get(&pool, first.id)
                .await
                .unwrap()
                .unwrap()
                .collapsed
        );
        assert!(SidebarSectionQueries::delete(&pool, second.id)
            .await
            .unwrap());
        assert!(!SidebarSectionQueries::delete(&pool, second.id)
            .await
            .unwrap());
        assert_eq!(SidebarSectionQueries::list(&pool).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn membership_is_atomic_and_delete_returns_bots_to_normal_groups() {
        let pool = pool().await;
        let bot_id = bot(&pool, "Atlas").await;
        let section = SidebarSectionQueries::create(&pool, "Research")
            .await
            .unwrap();
        SidebarSectionQueries::set_bot_group(&pool, bot_id, "pinned")
            .await
            .unwrap();
        SidebarSectionQueries::set_bot_group(&pool, bot_id, &format!("custom:{}", section.id))
            .await
            .unwrap();
        let rows = BotContactQueries::list_with_section(&pool).await.unwrap();
        let row = rows.iter().find(|row| row.0 == bot_id).unwrap();
        assert!(!row.1 && !row.2 && row.3 == Some(section.id));
        SidebarSectionQueries::set_bot_group(&pool, bot_id, "pinned")
            .await
            .unwrap();
        let rows = BotContactQueries::list_with_section(&pool).await.unwrap();
        let row = rows.iter().find(|row| row.0 == bot_id).unwrap();
        assert!(
            row.1 && row.3 == Some(section.id),
            "pin preserves manual membership"
        );

        SidebarSectionQueries::set_bot_group(&pool, bot_id, "hidden")
            .await
            .unwrap();
        let rows = BotContactQueries::list_with_section(&pool).await.unwrap();
        let row = rows.iter().find(|row| row.0 == bot_id).unwrap();
        assert!(
            row.2 && row.3 == Some(section.id),
            "hide preserves manual membership"
        );

        SidebarSectionQueries::delete(&pool, section.id)
            .await
            .unwrap();
        let rows = BotContactQueries::list_with_section(&pool).await.unwrap();
        let row = rows.iter().find(|row| row.0 == bot_id).unwrap();
        assert!(row.2 && row.3.is_none());
        SidebarSectionQueries::set_bot_group(&pool, bot_id, "agents")
            .await
            .unwrap();
        let rows = BotContactQueries::list_with_section(&pool).await.unwrap();
        let row = rows.iter().find(|row| row.0 == bot_id).unwrap();
        assert!(!row.1 && !row.2 && row.3.is_none());
    }

    #[tokio::test]
    async fn moves_use_section_local_order_and_roll_back_invalid_anchors() {
        let pool = pool().await;
        let a = bot(&pool, "A").await;
        let b = bot(&pool, "B").await;
        let c = bot(&pool, "C").await;
        crate::queries::BotQueries::reorder(&pool, &[a, b, c])
            .await
            .unwrap();
        let section = SidebarSectionQueries::create(&pool, "Research")
            .await
            .unwrap();
        let other = SidebarSectionQueries::create(&pool, "Launch")
            .await
            .unwrap();
        let group = format!("custom:{}", section.id);
        SidebarSectionQueries::move_bot(&pool, a, &group, None)
            .await
            .unwrap();
        SidebarSectionQueries::move_bot(&pool, b, &group, None)
            .await
            .unwrap();
        SidebarSectionQueries::move_bot(&pool, c, &group, Some(b))
            .await
            .unwrap();
        let rows = BotContactQueries::list_with_section(&pool).await.unwrap();
        let order: Vec<_> = rows
            .iter()
            .filter(|row| row.3 == Some(section.id))
            .map(|row| (row.0, row.4))
            .collect();
        assert_eq!(order, vec![(a, 0), (c, 1), (b, 2)]);
        let fleet_order: Vec<(String,)> =
            sqlx::query_as("SELECT id FROM bots ORDER BY sort_order, updated_at DESC")
                .fetch_all(&pool)
                .await
                .unwrap();
        assert_eq!(
            fleet_order[0].0,
            a.to_string(),
            "custom ordering must not rewrite office roster order"
        );

        let error =
            SidebarSectionQueries::move_bot(&pool, a, &format!("custom:{}", other.id), Some(c))
                .await
                .expect_err("anchor from another section must fail");
        assert!(error.contains("not in that section"), "{error}");
        let rows = BotContactQueries::list_with_section(&pool).await.unwrap();
        let a_row = rows.iter().find(|row| row.0 == a).unwrap();
        assert_eq!(a_row.3, Some(section.id));
        assert_eq!(a_row.4, 0);
    }

    #[tokio::test]
    async fn built_in_moves_update_global_order_and_preserve_the_underlying_section() {
        let pool = pool().await;
        let a = bot(&pool, "A").await;
        let b = bot(&pool, "B").await;
        let c = bot(&pool, "C").await;
        crate::queries::BotQueries::reorder(&pool, &[a, b, c])
            .await
            .unwrap();
        let section = SidebarSectionQueries::create(&pool, "Research")
            .await
            .unwrap();
        SidebarSectionQueries::move_bot(&pool, a, &format!("custom:{}", section.id), None)
            .await
            .unwrap();
        SidebarSectionQueries::move_bot(&pool, a, "pinned", Some(b))
            .await
            .unwrap();
        let rows = BotContactQueries::list_with_section(&pool).await.unwrap();
        let a_row = rows.iter().find(|row| row.0 == a).unwrap();
        assert!(a_row.1 && a_row.3 == Some(section.id));
        SidebarSectionQueries::move_bot(&pool, a, "agents", Some(c))
            .await
            .unwrap();
        let rows = BotContactQueries::list_with_section(&pool).await.unwrap();
        let a_row = rows.iter().find(|row| row.0 == a).unwrap();
        assert!(!a_row.1 && !a_row.2 && a_row.3.is_none());
        let fleet_order: Vec<(String,)> =
            sqlx::query_as("SELECT id FROM bots ORDER BY sort_order, updated_at DESC")
                .fetch_all(&pool)
                .await
                .unwrap();
        assert_eq!(
            fleet_order,
            vec![(b.to_string(),), (a.to_string(),), (c.to_string(),)]
        );
    }

    #[tokio::test]
    async fn names_are_bounded_unique_and_section_count_is_capped() {
        let pool = pool().await;
        assert!(validate_section_name("   ").is_err());
        assert!(validate_section_name(&"x".repeat(MAX_SECTION_NAME + 1)).is_err());
        assert!(SidebarSectionQueries::create(&pool, "Pinned")
            .await
            .is_err());
        SidebarSectionQueries::create(&pool, "Research")
            .await
            .unwrap();
        assert!(SidebarSectionQueries::create(&pool, "Research")
            .await
            .is_err());
        assert!(SidebarSectionQueries::create(&pool, "research")
            .await
            .is_err());
        for index in 1..MAX_SIDEBAR_SECTIONS {
            SidebarSectionQueries::create(&pool, &format!("Section {index}"))
                .await
                .unwrap();
        }
        assert!(SidebarSectionQueries::create(&pool, "One too many")
            .await
            .is_err());
        assert!(
            SidebarSectionQueries::set_bot_group(&pool, Uuid::new_v4(), "custom:missing")
                .await
                .is_err()
        );
    }
}
