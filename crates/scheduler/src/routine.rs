//! Routine definition and management

use chrono::{DateTime, Duration, Timelike, Utc};
use ravenbot_core::Routine;
use sqlx::SqlitePool;
use uuid::Uuid;

/// Bounded catch-up window for missed scheduled minutes (DEF-06).
///
/// When the process is asleep/down, `check_schedules` looks back at most
/// this far for a cron minute that matched but never ran. Older misses are
/// dropped deliberately: replaying days of backlog on wake would be worse
/// than skipping it. The window also bounds the backward scan in
/// [`scheduled_minute_to_fire`] to at most this many minutes per routine.
pub const CATCH_UP_WINDOW_SECS: i64 = 24 * 60 * 60;
/// [`CATCH_UP_WINDOW_SECS`] expressed in minutes (1440), the granularity
/// cron matching operates at.
pub const CATCH_UP_WINDOW_MINUTES: i64 = CATCH_UP_WINDOW_SECS / 60;

/// Truncate a timestamp to the start of its minute (cron granularity).
pub(crate) fn floor_to_minute(dt: DateTime<Utc>) -> DateTime<Utc> {
    dt.with_second(0)
        .unwrap_or(dt)
        .with_nanosecond(0)
        .unwrap_or(dt)
}

/// The scheduled minute a routine should fire for at `now`, if any.
///
/// Catch-up policy (one run, coalesced): scan backwards from the current
/// minute for the *latest* cron match that is strictly after the anchor
/// `max(last_run_at, created_at, now - CATCH_UP_WINDOW)` and return only
/// that one minute. Consequences, all deliberate:
///
/// - Multiple missed minutes (sleep/downtime) coalesce into a single run
///   for the most recent missed minute — never a backlog replay.
/// - A minute at or before `last_run_at` never refires: a run that
///   completed at 09:00:20 for the 09:00 slot suppresses the 09:00 slot
///   forever (no double-fire in the same minute or later).
/// - A minute at or before `created_at` never fires, so a newly created
///   or newly enabled routine does not retroactively run slots from
///   before it existed. (It may still catch up a slot within the window
///   that falls after its creation.)
/// - Matches older than the 24h window are ignored (bounded scan).
/// - `@manual` routines never fire on a timer.
///
/// Pure function of the routine's persisted timestamps, so it is unit
/// testable without a database or a mocked clock.
pub fn scheduled_minute_to_fire(routine: &Routine, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    let expr = crate::cron::CronParser::parse(&routine.schedule).ok()?;
    if expr.is_manual() {
        return None;
    }

    let anchor = routine
        .last_run_at
        .map(|last| last.max(routine.created_at))
        .unwrap_or(routine.created_at);
    let window_start = now - Duration::minutes(CATCH_UP_WINDOW_MINUTES);
    let lower_bound = anchor.max(window_start);

    // Latest matching minute <= now that is > lower_bound. The loop runs
    // at most CATCH_UP_WINDOW_MINUTES + 1 times because `candidate`
    // starts at floor(now) and stops once it reaches `lower_bound`,
    // which is >= now - window.
    let mut candidate = floor_to_minute(now);
    while candidate > lower_bound {
        if crate::cron::CronParser::matches(&expr, &candidate) {
            return Some(candidate);
        }
        candidate -= Duration::minutes(1);
    }
    None
}

/// Routine manager
pub struct RoutineManager {
    pool: SqlitePool,
}

impl RoutineManager {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }

    /// Create a new routine, enabled.
    pub async fn create(
        &self,
        bot_id: Uuid,
        name: &str,
        schedule: &str,
        instruction: &str,
    ) -> Result<Routine, String> {
        let routine = Routine::new(bot_id, name, schedule, instruction);
        self.insert(&routine).await?;
        Ok(routine)
    }

    /// Create a routine that is **paused from the first row**, so the scheduler
    /// cannot fire it between an insert and a follow-up update. Job installs
    /// and team imports use this: unattended work starts only when a human
    /// enables it.
    pub async fn create_paused(
        &self,
        bot_id: Uuid,
        name: &str,
        schedule: &str,
        instruction: &str,
    ) -> Result<Routine, String> {
        let mut routine = Routine::new(bot_id, name, schedule, instruction);
        routine.is_enabled = false;
        self.insert(&routine).await?;
        Ok(routine)
    }

    /// Validate and persist one routine.
    async fn insert(&self, routine: &Routine) -> Result<(), String> {
        // Validate the schedule even for @manual, so a typo cannot be stored.
        crate::cron::CronParser::parse(&routine.schedule)?;

        sqlx::query(
            "INSERT INTO routines (id, bot_id, name, description, schedule, instruction, is_enabled, last_run_at, created_at, updated_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)"
        )
        .bind(routine.id.to_string())
        .bind(routine.bot_id.to_string())
        .bind(&routine.name)
        .bind(&routine.description)
        .bind(&routine.schedule)
        .bind(&routine.instruction)
        .bind(routine.is_enabled)
        .bind(routine.last_run_at.map(|dt| dt.to_rfc3339()))
        .bind(routine.created_at.to_rfc3339())
        .bind(routine.updated_at.to_rfc3339())
        .execute(&self.pool)
        .await
        .map_err(|e| e.to_string())?;

        tracing::info!(routine_id = %routine.id, enabled = routine.is_enabled, "Routine created");
        Ok(())
    }

    /// Update a routine
    pub async fn update(&self, routine: &Routine) -> Result<(), String> {
        sqlx::query(
            "UPDATE routines SET name = ?, description = ?, schedule = ?, instruction = ?, is_enabled = ?, updated_at = ?
             WHERE id = ?"
        )
        .bind(&routine.name)
        .bind(&routine.description)
        .bind(&routine.schedule)
        .bind(&routine.instruction)
        .bind(routine.is_enabled)
        .bind(routine.updated_at.to_rfc3339())
        .bind(routine.id.to_string())
        .execute(&self.pool)
        .await
        .map_err(|e| e.to_string())?;

        Ok(())
    }

    /// Delete a routine
    pub async fn delete(&self, routine_id: Uuid) -> Result<(), String> {
        sqlx::query("DELETE FROM routines WHERE id = ?")
            .bind(routine_id.to_string())
            .execute(&self.pool)
            .await
            .map_err(|e| e.to_string())?;

        Ok(())
    }

    /// Get a routine by ID
    pub async fn get(&self, routine_id: Uuid) -> Result<Option<Routine>, String> {
        let row: Option<(String, String, String, String, String, String, bool, Option<String>, String, String)> = sqlx::query_as(
            "SELECT id, bot_id, name, description, schedule, instruction, is_enabled, last_run_at, created_at, updated_at
             FROM routines WHERE id = ?"
        )
        .bind(routine_id.to_string())
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| e.to_string())?;

        Ok(row.and_then(|row| {
            Some(Routine {
                id: Uuid::parse_str(&row.0).ok()?,
                bot_id: Uuid::parse_str(&row.1).ok()?,
                name: row.2.clone(),
                description: row.3.clone(),
                schedule: row.4.clone(),
                instruction: row.5.clone(),
                is_enabled: row.6,
                last_run_at: row.7.as_ref().and_then(|s| {
                    chrono::DateTime::parse_from_rfc3339(s)
                        .map(|dt| dt.with_timezone(&Utc))
                        .ok()
                }),
                created_at: chrono::DateTime::parse_from_rfc3339(&row.8)
                    .map(|dt| dt.with_timezone(&Utc))
                    .unwrap_or_else(|_| Utc::now()),
                updated_at: chrono::DateTime::parse_from_rfc3339(&row.9)
                    .map(|dt| dt.with_timezone(&Utc))
                    .unwrap_or_else(|_| Utc::now()),
            })
        }))
    }

    /// Get all routines for a bot
    pub async fn list_for_bot(&self, bot_id: Uuid) -> Result<Vec<Routine>, String> {
        let rows: Vec<(String, String, String, String, String, String, bool, Option<String>, String, String)> = sqlx::query_as(
            "SELECT id, bot_id, name, description, schedule, instruction, is_enabled, last_run_at, created_at, updated_at
             FROM routines WHERE bot_id = ?
             ORDER BY name"
        )
        .bind(bot_id.to_string())
        .fetch_all(&self.pool)
        .await
        .map_err(|e| e.to_string())?;

        let routines = rows
            .iter()
            .filter_map(|row| {
                Some(Routine {
                    id: Uuid::parse_str(&row.0).ok()?,
                    bot_id: Uuid::parse_str(&row.1).ok()?,
                    name: row.2.clone(),
                    description: row.3.clone(),
                    schedule: row.4.clone(),
                    instruction: row.5.clone(),
                    is_enabled: row.6,
                    last_run_at: row.7.as_ref().and_then(|s| {
                        chrono::DateTime::parse_from_rfc3339(s)
                            .map(|dt| dt.with_timezone(&Utc))
                            .ok()
                    }),
                    created_at: chrono::DateTime::parse_from_rfc3339(&row.8)
                        .map(|dt| dt.with_timezone(&Utc))
                        .unwrap_or_else(|_| Utc::now()),
                    updated_at: chrono::DateTime::parse_from_rfc3339(&row.9)
                        .map(|dt| dt.with_timezone(&Utc))
                        .unwrap_or_else(|_| Utc::now()),
                })
            })
            .collect();

        Ok(routines)
    }

    /// Get all enabled routines
    pub async fn list_enabled(&self) -> Result<Vec<Routine>, String> {
        let rows: Vec<(String, String, String, String, String, String, bool, Option<String>, String, String)> = sqlx::query_as(
            "SELECT id, bot_id, name, description, schedule, instruction, is_enabled, last_run_at, created_at, updated_at
             FROM routines WHERE is_enabled = 1"
        )
        .fetch_all(&self.pool)
        .await
        .map_err(|e| e.to_string())?;

        let routines = rows
            .iter()
            .filter_map(|row| {
                Some(Routine {
                    id: Uuid::parse_str(&row.0).ok()?,
                    bot_id: Uuid::parse_str(&row.1).ok()?,
                    name: row.2.clone(),
                    description: row.3.clone(),
                    schedule: row.4.clone(),
                    instruction: row.5.clone(),
                    is_enabled: row.6,
                    last_run_at: row.7.as_ref().and_then(|s| {
                        chrono::DateTime::parse_from_rfc3339(s)
                            .map(|dt| dt.with_timezone(&Utc))
                            .ok()
                    }),
                    created_at: chrono::DateTime::parse_from_rfc3339(&row.8)
                        .map(|dt| dt.with_timezone(&Utc))
                        .unwrap_or_else(|_| Utc::now()),
                    updated_at: chrono::DateTime::parse_from_rfc3339(&row.9)
                        .map(|dt| dt.with_timezone(&Utc))
                        .unwrap_or_else(|_| Utc::now()),
                })
            })
            .collect();

        Ok(routines)
    }

    /// Mark a routine as executed at `at` (its completion time).
    ///
    /// Callers must invoke this only *after* execution completes; the
    /// scheduler relies on `last_run_at` being a completion timestamp so
    /// [`scheduled_minute_to_fire`] can suppress refires of that slot.
    pub async fn mark_executed_at(
        &self,
        routine_id: Uuid,
        at: DateTime<Utc>,
    ) -> Result<(), String> {
        let ts = at.to_rfc3339();
        sqlx::query("UPDATE routines SET last_run_at = ?, updated_at = ? WHERE id = ?")
            .bind(&ts)
            .bind(&ts)
            .bind(routine_id.to_string())
            .execute(&self.pool)
            .await
            .map_err(|e| e.to_string())?;

        Ok(())
    }

    /// Mark a routine as executed now. See [`Self::mark_executed_at`].
    pub async fn mark_executed(&self, routine_id: Uuid) -> Result<(), String> {
        self.mark_executed_at(routine_id, Utc::now()).await
    }

    /// Check which routines should run now.
    pub async fn check_schedules(&self) -> Result<Vec<Routine>, String> {
        self.check_schedules_at(Utc::now()).await
    }

    /// Check which routines should run at `now`, applying the bounded
    /// catch-up policy in [`scheduled_minute_to_fire`]: a routine is due
    /// at most once, for its latest missed matching minute within the
    /// last [`CATCH_UP_WINDOW_SECS`] seconds.
    pub async fn check_schedules_at(&self, now: DateTime<Utc>) -> Result<Vec<Routine>, String> {
        let enabled = self.list_enabled().await?;

        let mut due = Vec::new();
        for routine in enabled {
            if let Some(scheduled) = scheduled_minute_to_fire(&routine, now) {
                if scheduled < floor_to_minute(now) {
                    // Surface the catch-up in logs instead of silently
                    // replaying (or silently dropping) a missed minute.
                    tracing::info!(
                        routine_id = %routine.id,
                        routine_name = %routine.name,
                        scheduled_minute = %scheduled,
                        "Routine catching up missed scheduled minute (coalesced to one run)"
                    );
                }
                due.push(routine);
            }
        }

        Ok(due)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::DateTime;
    use sqlx::SqlitePool;

    fn dt(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s)
            .expect("test timestamp")
            .with_timezone(&Utc)
    }

    fn fixed_routine(
        schedule: &str,
        created_at: DateTime<Utc>,
        last_run_at: Option<DateTime<Utc>>,
    ) -> Routine {
        let mut routine = Routine::new(Uuid::new_v4(), "t", schedule, "x");
        routine.created_at = created_at;
        routine.last_run_at = last_run_at;
        routine
    }

    #[test]
    fn current_minute_is_due() {
        let r = fixed_routine("0 9 * * *", dt("2026-01-01T00:00:00Z"), None);
        assert_eq!(
            scheduled_minute_to_fire(&r, dt("2026-01-05T09:00:30Z")),
            Some(dt("2026-01-05T09:00:00Z"))
        );
    }

    #[test]
    fn missed_minutes_coalesce_to_latest_one() {
        // Every 15 min; last completed 06:00, now 10:07: the missed
        // 06:15..10:00 slots must surface as exactly one run, for 10:00.
        let r = fixed_routine(
            "*/15 * * * *",
            dt("2026-01-01T00:00:00Z"),
            Some(dt("2026-01-05T06:00:10Z")),
        );
        assert_eq!(
            scheduled_minute_to_fire(&r, dt("2026-01-05T10:07:00Z")),
            Some(dt("2026-01-05T10:00:00Z"))
        );
    }

    #[test]
    fn catch_up_after_downtime_within_window() {
        // Daily 09:00, last ran yesterday, process back at 10:00 today:
        // today's missed 09:00 slot fires once, late (previously lost).
        let r = fixed_routine(
            "0 9 * * *",
            dt("2026-01-01T00:00:00Z"),
            Some(dt("2026-01-04T09:00:10Z")),
        );
        assert_eq!(
            scheduled_minute_to_fire(&r, dt("2026-01-05T10:00:00Z")),
            Some(dt("2026-01-05T09:00:00Z"))
        );
    }

    #[test]
    fn slot_older_than_catch_up_window_is_dropped() {
        // Mondays 09:00; now Wednesday 10:00 — the latest slot (Monday
        // 09:00) is ~49h ago, outside the 24h window, so nothing fires.
        let r = fixed_routine("0 9 * * 1", dt("2026-01-01T00:00:00Z"), None);
        assert_eq!(
            scheduled_minute_to_fire(&r, dt("2026-01-07T10:00:00Z")),
            None
        );
    }

    #[test]
    fn no_double_fire_for_slot_that_already_completed() {
        // Completed at 09:00:20 for the 09:00 slot: not due again later
        // in the same minute, nor later that morning.
        let r = fixed_routine(
            "0 9 * * *",
            dt("2026-01-01T00:00:00Z"),
            Some(dt("2026-01-05T09:00:20Z")),
        );
        assert_eq!(
            scheduled_minute_to_fire(&r, dt("2026-01-05T09:00:45Z")),
            None
        );
        assert_eq!(
            scheduled_minute_to_fire(&r, dt("2026-01-05T09:30:00Z")),
            None
        );

        // Every-minute routine completed 09:00:20: suppressed for the
        // rest of 09:00, due again at 09:01 (a genuinely new slot).
        let every = fixed_routine(
            "* * * * *",
            dt("2026-01-01T00:00:00Z"),
            Some(dt("2026-01-05T09:00:20Z")),
        );
        assert_eq!(
            scheduled_minute_to_fire(&every, dt("2026-01-05T09:00:45Z")),
            None
        );
        assert_eq!(
            scheduled_minute_to_fire(&every, dt("2026-01-05T09:01:05Z")),
            Some(dt("2026-01-05T09:01:00Z"))
        );
    }

    #[test]
    fn slots_before_creation_never_fire() {
        // Created today at 09:30, after the 09:00 slot: no retroactive
        // catch-up today, but tomorrow's slot works normally.
        let r = fixed_routine("0 9 * * *", dt("2026-01-05T09:30:00Z"), None);
        assert_eq!(
            scheduled_minute_to_fire(&r, dt("2026-01-05T10:00:00Z")),
            None
        );
        assert_eq!(
            scheduled_minute_to_fire(&r, dt("2026-01-06T09:05:00Z")),
            Some(dt("2026-01-06T09:00:00Z"))
        );
    }

    #[test]
    fn manual_routine_never_fires_on_timer() {
        let r = fixed_routine("@manual", dt("2026-01-01T00:00:00Z"), None);
        assert_eq!(
            scheduled_minute_to_fire(&r, dt("2026-01-05T09:00:00Z")),
            None
        );
    }

    #[test]
    fn future_slot_is_not_due() {
        let r = fixed_routine(
            "0 9 * * *",
            dt("2026-01-01T00:00:00Z"),
            Some(dt("2026-01-04T09:00:10Z")),
        );
        assert_eq!(
            scheduled_minute_to_fire(&r, dt("2026-01-05T08:00:00Z")),
            None
        );
    }

    async fn memory_manager() -> (RoutineManager, SqlitePool) {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .expect("memory pool");
        sqlx::query(
            "CREATE TABLE routines (
                 id TEXT PRIMARY KEY, bot_id TEXT NOT NULL, name TEXT NOT NULL,
                 description TEXT NOT NULL DEFAULT '', schedule TEXT NOT NULL,
                 instruction TEXT NOT NULL, is_enabled INTEGER NOT NULL DEFAULT 1,
                 last_run_at TEXT, created_at TEXT NOT NULL, updated_at TEXT NOT NULL
             )",
        )
        .execute(&pool)
        .await
        .expect("routines table");
        (RoutineManager::new(pool.clone()), pool)
    }

    async fn insert(pool: &SqlitePool, routine: &Routine) {
        sqlx::query(
            "INSERT INTO routines (id, bot_id, name, description, schedule, instruction, is_enabled, last_run_at, created_at, updated_at)
             VALUES (?, ?, ?, ?, ?, ?, 1, ?, ?, ?)",
        )
        .bind(routine.id.to_string())
        .bind(routine.bot_id.to_string())
        .bind(&routine.name)
        .bind(&routine.description)
        .bind(&routine.schedule)
        .bind(&routine.instruction)
        .bind(routine.last_run_at.map(|d| d.to_rfc3339()))
        .bind(routine.created_at.to_rfc3339())
        .bind(routine.updated_at.to_rfc3339())
        .execute(pool)
        .await
        .expect("insert routine");
    }

    #[tokio::test]
    async fn check_schedules_at_catches_up_once_and_skips_completed_and_pre_creation_slots() {
        let (manager, pool) = memory_manager().await;
        let now = dt("2026-01-05T10:07:00Z");

        // A: daily 09:00, last ran yesterday -> missed today 09:00, due.
        let a = fixed_routine(
            "0 9 * * *",
            dt("2026-01-01T00:00:00Z"),
            Some(dt("2026-01-04T09:00:10Z")),
        );
        // B: every 15 min, last completed 06:00 -> many missed slots,
        // due exactly once (coalesced).
        let b = fixed_routine(
            "*/15 * * * *",
            dt("2026-01-01T00:00:00Z"),
            Some(dt("2026-01-05T06:00:10Z")),
        );
        // C: daily 09:00, already completed today at 09:00:20 -> not due.
        let c = fixed_routine(
            "0 9 * * *",
            dt("2026-01-01T00:00:00Z"),
            Some(dt("2026-01-05T09:00:20Z")),
        );
        // D: created today 09:30, after the 09:00 slot -> not due.
        let d = fixed_routine("0 9 * * *", dt("2026-01-05T09:30:00Z"), None);
        // E: manual -> not due.
        let e = fixed_routine("@manual", dt("2026-01-01T00:00:00Z"), None);
        for r in [&a, &b, &c, &d, &e] {
            insert(&pool, r).await;
        }

        let due = manager.check_schedules_at(now).await.expect("check");
        let ids: Vec<Uuid> = due.iter().map(|r| r.id).collect();
        assert_eq!(ids, vec![a.id, b.id], "only A (catch-up) and B (once)");

        // Completing A at `now` must remove it on the next check at the
        // same instant — no double-fire of a completed slot.
        manager.mark_executed_at(a.id, now).await.expect("mark");
        let due = manager.check_schedules_at(now).await.expect("check again");
        let ids: Vec<Uuid> = due.iter().map(|r| r.id).collect();
        assert_eq!(ids, vec![b.id]);
    }
}
