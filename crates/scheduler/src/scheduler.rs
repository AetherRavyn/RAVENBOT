//! Main scheduler for managing routine execution
//!
//! DEF-06 notes: due routines run under a semaphore capped by
//! `SchedulerConfig::max_concurrent` (never more than that many executor
//! futures alive at once, regardless of batch size), each execution is
//! bounded by `routine_timeout_secs`, and a routine's `last_run_at` is
//! advanced only *after* its executor completes successfully. Failed or
//! timed-out attempts leave `last_run_at` untouched but are remembered
//! in-memory per scheduled minute (see `failed_attempts`), so the next
//! tick does not hot-refire the same slot; a later slot, a genuine new
//! minute, or a process restart (which clears the in-memory guard) may
//! retry. There is no persisted failure/status column on `routines`, so
//! failure is surfaced via logs and the absence of a `last_run_at`
//! advance — not silently recorded as a successful run.

use crate::routine::{floor_to_minute, scheduled_minute_to_fire, RoutineManager};
use crate::trigger::{EventTrigger, TriggerEvent};
use chrono::{DateTime, Utc};
use ravenbot_core::Routine;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use tokio::sync::{RwLock, Semaphore};
use tokio::task::JoinSet;
use tokio::time::{interval, Duration};
use uuid::Uuid;

/// Scheduler configuration
#[derive(Debug, Clone)]
pub struct SchedulerConfig {
    /// How often to check for due routines (in seconds)
    pub check_interval_secs: u64,
    /// Maximum concurrent routine executions. Enforced with a semaphore
    /// in `Scheduler`; `0` is clamped to `1`.
    pub max_concurrent: usize,
    /// Timeout for individual routine execution (in seconds).
    /// `0` means no timeout.
    pub routine_timeout_secs: u64,
}

impl Default for SchedulerConfig {
    fn default() -> Self {
        Self {
            check_interval_secs: 60,
            max_concurrent: 5,
            routine_timeout_secs: 300,
        }
    }
}

/// Callback that actually executes a due routine (send instruction to bot).
/// Installed by the application shell; without it, due routines are only logged.
pub type RoutineExecutor = Arc<
    dyn Fn(
            Routine,
        )
            -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send>>
        + Send
        + Sync,
>;

/// Main scheduler
pub struct Scheduler {
    routine_manager: Arc<RoutineManager>,
    config: SchedulerConfig,
    triggers: Arc<RwLock<Vec<EventTrigger>>>,
    running: Arc<RwLock<bool>>,
    executor: RwLock<Option<RoutineExecutor>>,
    /// Bounds live executor futures to `config.max_concurrent` (min 1).
    /// Tasks beyond the cap wait on `acquire()`; they do not run.
    semaphore: Arc<Semaphore>,
    /// Last scheduled minute per routine that was attempted but did not
    /// complete successfully in this process (ONE entry per routine, so
    /// memory is bounded by the routine count). Written optimistically
    /// before a task spawns and removed on success; retained on failure,
    /// timeout, or panic. `check_schedules` alone cannot express this
    /// because a failed attempt deliberately leaves `last_run_at`
    /// unchanged — without this guard the next tick would refire the
    /// same minute indefinitely. Next scheduled minutes have a different
    /// key and are unaffected.
    failed_attempts: Arc<RwLock<HashMap<Uuid, DateTime<Utc>>>>,
}

impl Scheduler {
    pub fn new(routine_manager: Arc<RoutineManager>, config: SchedulerConfig) -> Self {
        let permits = config.max_concurrent.max(1);
        if config.max_concurrent == 0 {
            tracing::warn!("SchedulerConfig.max_concurrent=0 clamped to 1");
        }
        Self {
            routine_manager,
            config,
            triggers: Arc::new(RwLock::new(Vec::new())),
            running: Arc::new(RwLock::new(false)),
            executor: RwLock::new(None),
            semaphore: Arc::new(Semaphore::new(permits)),
            failed_attempts: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    /// Install the routine executor so due routines really run
    pub async fn set_executor(&self, executor: RoutineExecutor) {
        *self.executor.write().await = Some(executor);
    }

    /// Start the scheduler
    pub async fn start(&self) {
        let mut running = self.running.write().await;
        *running = true;
        drop(running);

        tracing::info!("Scheduler started");

        let mut ticker = interval(Duration::from_secs(self.config.check_interval_secs));

        loop {
            ticker.tick().await;

            // Check if still running
            if !*self.running.read().await {
                break;
            }

            // Check for due routines (includes bounded catch-up for
            // minutes missed while asleep/down; see routine.rs).
            match self.routine_manager.check_schedules().await {
                Ok(due_routines) => self.execute_due_routines(due_routines).await,
                Err(e) => {
                    tracing::error!(error = %e, "Failed to check schedules");
                }
            }
        }

        tracing::info!("Scheduler stopped");
    }

    /// Stop the scheduler
    pub async fn stop(&self) {
        let mut running = self.running.write().await;
        *running = false;
    }

    /// Execute every due routine, with at most `max_concurrent` executor
    /// futures running at once (semaphore sliding window via `JoinSet`).
    ///
    /// Awaiting the whole batch before the next tick is deliberate: it
    /// guarantees a routine cannot be picked up by a later tick while an
    /// earlier attempt is still in flight (which, combined with
    /// mark-only-on-success, would double-fire). The cost — a slow batch
    /// delays the next schedule check — is covered by the catch-up
    /// policy in `check_schedules`, and is bounded by
    /// `routine_timeout_secs` per routine.
    async fn execute_due_routines(&self, due_routines: Vec<Routine>) {
        if due_routines.is_empty() {
            return;
        }
        let executor = self.executor.read().await.clone();
        let tick_now = Utc::now();
        let timeout_secs = self.config.routine_timeout_secs;

        let mut seen: HashSet<Uuid> = HashSet::new();
        let mut tasks: JoinSet<(Uuid, Result<(), String>)> = JoinSet::new();

        for routine in due_routines {
            // Defensive dedupe: a routine must never run twice in a tick.
            if !seen.insert(routine.id) {
                tracing::warn!(
                    routine_id = %routine.id,
                    "Duplicate due routine in one tick; skipping duplicate"
                );
                continue;
            }

            let scheduled_minute = scheduled_minute_to_fire(&routine, tick_now)
                .unwrap_or_else(|| floor_to_minute(tick_now));

            // Suppress refire of a scheduled minute that already failed
            // (or is still in flight) in this process. See field docs.
            if let Some(failed) = self.failed_attempts.read().await.get(&routine.id) {
                if *failed == scheduled_minute {
                    tracing::warn!(
                        routine_id = %routine.id,
                        routine_name = %routine.name,
                        scheduled_minute = %scheduled_minute,
                        "Skipping refire of already-attempted scheduled minute"
                    );
                    continue;
                }
            }
            // Optimistic guard: record the attempt before spawning so a
            // panicking/aborted task also suppresses an immediate refire.
            // Removed below only on confirmed success.
            self.failed_attempts
                .write()
                .await
                .insert(routine.id, scheduled_minute);

            tracing::info!(
                routine_id = %routine.id,
                routine_name = %routine.name,
                scheduled_minute = %scheduled_minute,
                "Executing scheduled routine"
            );

            let semaphore = self.semaphore.clone();
            let manager = self.routine_manager.clone();
            let executor = executor.clone();
            let routine_id = routine.id;
            tasks.spawn(async move {
                // The cap: excess tasks park here, executor not yet run.
                let _permit = match semaphore.acquire().await {
                    Ok(permit) => permit,
                    Err(_) => return (routine_id, Err("scheduler semaphore closed".to_string())),
                };
                let result = run_routine_once(manager, executor, timeout_secs, routine).await;
                (routine_id, result)
            });
        }

        while let Some(joined) = tasks.join_next().await {
            match joined {
                Ok((routine_id, Ok(()))) => {
                    self.failed_attempts.write().await.remove(&routine_id);
                }
                Ok((routine_id, Err(e))) => {
                    // Deliberately NOT marked executed: `last_run_at` is
                    // unchanged, so this is not recorded as a run. The
                    // in-memory guard above prevents a hot refire loop
                    // for the same scheduled minute.
                    tracing::error!(
                        routine_id = %routine_id,
                        error = %e,
                        "Failed to execute routine; last_run_at not advanced"
                    );
                }
                Err(e) => {
                    // Panicked/aborted task: not marked executed, and
                    // the optimistic guard remains in place.
                    tracing::error!(
                        error = %e,
                        "Scheduled routine task did not complete"
                    );
                }
            }
        }
    }

    /// Add an event trigger
    pub async fn add_trigger(&self, trigger: EventTrigger) {
        let mut triggers = self.triggers.write().await;
        triggers.push(trigger);
    }

    /// Remove a trigger
    pub async fn remove_trigger(&self, trigger_id: Uuid) {
        let mut triggers = self.triggers.write().await;
        triggers.retain(|t| t.id != trigger_id);
    }

    /// Trigger all routines matching an event
    pub async fn trigger_event(&self, event: TriggerEvent) -> Result<Vec<Uuid>, String> {
        let triggers = self.triggers.read().await;
        let mut routine_ids = Vec::new();

        for trigger in triggers.iter() {
            if !trigger.enabled {
                continue;
            }

            let matches = match (&trigger.event, &event) {
                (
                    TriggerEvent::CronSchedule { routine_id: r1 },
                    TriggerEvent::CronSchedule { routine_id: r2 },
                ) => r1 == r2,
                (
                    TriggerEvent::UserMessage { bot_id: b1, .. },
                    TriggerEvent::UserMessage { bot_id: b2, .. },
                ) => b1 == b2,
                (
                    TriggerEvent::TaskCompleted { bot_id: b1, .. },
                    TriggerEvent::TaskCompleted { bot_id: b2, .. },
                ) => b1 == b2,
                _ => false,
            };

            if matches {
                routine_ids.push(trigger.routine_id);
            }
        }

        Ok(routine_ids)
    }

    /// Check if scheduler is running
    /// Active configuration (interval / concurrency / timeout), for status UIs.
    pub fn config(&self) -> &SchedulerConfig {
        &self.config
    }

    pub async fn is_running(&self) -> bool {
        *self.running.read().await
    }
}

/// Run one routine to completion, bounded by `timeout_secs`
/// (0 = unbounded), and only then advance `last_run_at`.
///
/// Returns `Err` — without marking executed — when no executor is
/// installed, when the executor errors, on timeout, or when recording
/// completion in the database fails.
async fn run_routine_once(
    manager: Arc<RoutineManager>,
    executor: Option<RoutineExecutor>,
    timeout_secs: u64,
    routine: Routine,
) -> Result<(), String> {
    let Some(executor) = executor else {
        return Err("no routine executor installed".to_string());
    };
    let routine_id = routine.id;

    let execution = executor(routine);
    let result = if timeout_secs > 0 {
        match tokio::time::timeout(Duration::from_secs(timeout_secs), execution).await {
            Ok(result) => result,
            Err(_) => Err(format!("routine timed out after {timeout_secs}s")),
        }
    } else {
        execution.await
    };

    match result {
        Ok(()) => {
            manager.mark_executed(routine_id).await?;
            Ok(())
        }
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::routine::scheduled_minute_to_fire;
    use chrono::Timelike;
    use sqlx::SqlitePool;
    use std::sync::atomic::{AtomicUsize, Ordering};

    async fn memory_scheduler(
        max_concurrent: usize,
        routine_timeout_secs: u64,
    ) -> (Scheduler, Arc<RoutineManager>, SqlitePool) {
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
        let manager = Arc::new(RoutineManager::new(pool.clone()));
        let config = SchedulerConfig {
            max_concurrent,
            routine_timeout_secs,
            ..SchedulerConfig::default()
        };
        (Scheduler::new(manager.clone(), config), manager, pool)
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

    /// A routine whose (daily) cron slot was `minutes_ago` minutes ago,
    /// created an hour before that slot. Its scheduled minute is
    /// deterministic regardless of when the test runs.
    fn slot_routine(minutes_ago: i64) -> Routine {
        let slot = floor_to_minute(Utc::now()) - chrono::Duration::minutes(minutes_ago);
        let mut routine = Routine::new(
            Uuid::new_v4(),
            "slot",
            format!("{} {} * * *", slot.minute(), slot.hour()),
            "x",
        );
        routine.created_at = slot - chrono::Duration::hours(1);
        routine
    }

    fn every_minute_routine() -> Routine {
        let mut routine = Routine::new(Uuid::new_v4(), "every", "* * * * *", "x");
        routine.created_at = floor_to_minute(Utc::now()) - chrono::Duration::hours(2);
        routine
    }

    #[tokio::test]
    async fn concurrency_cap_is_respected_and_work_runs_in_parallel() {
        let (scheduler, _manager, _pool) = memory_scheduler(2, 30).await;

        let current = Arc::new(AtomicUsize::new(0));
        let max_seen = Arc::new(AtomicUsize::new(0));
        let calls = Arc::new(AtomicUsize::new(0));
        let executor: RoutineExecutor = {
            let current = current.clone();
            let max_seen = max_seen.clone();
            let calls = calls.clone();
            Arc::new(move |_routine: Routine| {
                let current = current.clone();
                let max_seen = max_seen.clone();
                let calls = calls.clone();
                Box::pin(async move {
                    let now = current.fetch_add(1, Ordering::SeqCst) + 1;
                    max_seen.fetch_max(now, Ordering::SeqCst);
                    calls.fetch_add(1, Ordering::SeqCst);
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    current.fetch_sub(1, Ordering::SeqCst);
                    Ok(())
                })
            })
        };
        scheduler.set_executor(executor).await;

        let due: Vec<Routine> = (0..6).map(|_| every_minute_routine()).collect();
        scheduler.execute_due_routines(due).await;

        assert_eq!(calls.load(Ordering::SeqCst), 6);
        // == cap (not 1) proves routines really overlap; <= cap is the
        // actual DEF-06 requirement.
        assert_eq!(
            max_seen.load(Ordering::SeqCst),
            2,
            "semaphore must cap concurrent executions at max_concurrent=2"
        );
    }

    #[tokio::test]
    async fn success_marks_executed_after_completion_and_slot_does_not_refire() {
        let (scheduler, manager, pool) = memory_scheduler(5, 30).await;
        let routine = slot_routine(120);
        insert(&pool, &routine).await;

        let calls = Arc::new(AtomicUsize::new(0));
        let executor: RoutineExecutor = {
            let calls = calls.clone();
            Arc::new(move |_routine: Routine| {
                let calls = calls.clone();
                Box::pin(async move {
                    calls.fetch_add(1, Ordering::SeqCst);
                    Ok(())
                })
            })
        };
        scheduler.set_executor(executor).await;
        scheduler.execute_due_routines(vec![routine.clone()]).await;

        assert_eq!(calls.load(Ordering::SeqCst), 1);
        let fresh = manager
            .get(routine.id)
            .await
            .expect("get")
            .expect("routine row");
        assert!(
            fresh.last_run_at.is_some(),
            "last_run_at must advance after successful completion"
        );
        assert_eq!(
            scheduled_minute_to_fire(&fresh, Utc::now()),
            None,
            "a completed slot must never be due again"
        );
    }

    #[tokio::test]
    async fn duplicate_due_entries_in_one_tick_fire_once() {
        let (scheduler, _manager, _pool) = memory_scheduler(5, 30).await;
        let calls = Arc::new(AtomicUsize::new(0));
        let executor: RoutineExecutor = {
            let calls = calls.clone();
            Arc::new(move |_routine: Routine| {
                let calls = calls.clone();
                Box::pin(async move {
                    calls.fetch_add(1, Ordering::SeqCst);
                    Ok(())
                })
            })
        };
        scheduler.set_executor(executor).await;

        let routine = slot_routine(120);
        scheduler
            .execute_due_routines(vec![routine.clone(), routine])
            .await;
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn failure_does_not_mark_and_does_not_refire_same_scheduled_minute() {
        let (scheduler, manager, pool) = memory_scheduler(5, 30).await;
        let routine = slot_routine(120);
        insert(&pool, &routine).await;

        let calls = Arc::new(AtomicUsize::new(0));
        let executor: RoutineExecutor = {
            let calls = calls.clone();
            Arc::new(move |_routine: Routine| {
                let calls = calls.clone();
                Box::pin(async move {
                    calls.fetch_add(1, Ordering::SeqCst);
                    Err("boom".to_string())
                })
            })
        };
        scheduler.set_executor(executor).await;

        scheduler.execute_due_routines(vec![routine.clone()]).await;
        let fresh = manager
            .get(routine.id)
            .await
            .expect("get")
            .expect("routine row");
        assert!(
            fresh.last_run_at.is_none(),
            "a failed execution must not consume the minute"
        );

        // Same snapshot, immediate second tick: the in-memory failed
        // guard for this scheduled minute prevents a hot refire loop.
        scheduler.execute_due_routines(vec![routine]).await;
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn timeout_bounds_execution_and_does_not_mark() {
        let (scheduler, manager, pool) = memory_scheduler(5, 1).await;
        let routine = slot_routine(120);
        insert(&pool, &routine).await;

        let calls = Arc::new(AtomicUsize::new(0));
        let executor: RoutineExecutor = {
            let calls = calls.clone();
            Arc::new(move |_routine: Routine| {
                let calls = calls.clone();
                Box::pin(async move {
                    calls.fetch_add(1, Ordering::SeqCst);
                    tokio::time::sleep(Duration::from_secs(10)).await;
                    Ok(())
                })
            })
        };
        scheduler.set_executor(executor).await;

        let start = std::time::Instant::now();
        scheduler.execute_due_routines(vec![routine.clone()]).await;
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "routine_timeout_secs=1 must bound a 10s executor, took {:?}",
            start.elapsed()
        );

        let fresh = manager
            .get(routine.id)
            .await
            .expect("get")
            .expect("routine row");
        assert!(fresh.last_run_at.is_none());

        // Timed-out slot is likewise guarded against immediate refire.
        scheduler.execute_due_routines(vec![routine]).await;
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn missing_executor_does_not_mark_executed() {
        let (scheduler, manager, pool) = memory_scheduler(5, 30).await;
        let routine = slot_routine(120);
        insert(&pool, &routine).await;

        scheduler.execute_due_routines(vec![routine.clone()]).await;

        let fresh = manager
            .get(routine.id)
            .await
            .expect("get")
            .expect("routine row");
        assert!(
            fresh.last_run_at.is_none(),
            "with no executor installed the routine has not run"
        );
    }
}
