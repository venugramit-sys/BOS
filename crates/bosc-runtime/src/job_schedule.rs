//! Turns active `job` catalog rows into `_bos_job_queue` rows when their cron is due.
//! `next_run_at` is stored on the job definition so a restart does not enqueue the same minute twice.

use chrono::{DateTime, Datelike, TimeZone, Timelike, Utc};
use sqlx::Row;
use uuid::Uuid;

use crate::{BosEngine, RuntimeError};

impl BosEngine {
    /// Enqueue every active job whose cron matches the current minute and whose `next_run_at` has passed.
    pub async fn schedule_due_jobs(&self) -> Result<usize, RuntimeError> {
        let pool = self.pool_fast();
        let cached_ready = self
            .job_tables_ready
            .load(std::sync::atomic::Ordering::Acquire);
        let ready = match cached_ready {
            2 => true,
            _ => {
                let checked: bool = sqlx::query_scalar(
                    "SELECT to_regclass('_bos_meta_objects') IS NOT NULL AND to_regclass('_bos_job_queue') IS NOT NULL",
                )
                .fetch_one(&pool)
                .await
                .unwrap_or(false);
                if checked {
                    self.job_tables_ready
                        .store(2, std::sync::atomic::Ordering::Release);
                }
                checked
            }
        };
        if !ready {
            return Ok(0);
        }

        let rows = sqlx::query(
            r#"SELECT object_id, object_name, definition
               FROM "_bos_meta_objects"
               WHERE object_type = 'job' AND status = 'active'"#,
        )
        .fetch_all(&pool)
        .await?;

        let now = Utc::now();
        let mut enqueued = 0usize;
        for row in rows {
            let object_id: Uuid = row.try_get("object_id")?;
            let name: String = row.try_get("object_name")?;
            let mut definition: serde_json::Value = row.try_get("definition")?;
            let enabled = definition.get("enabled").and_then(|v| v.as_bool()).unwrap_or(false);
            if !enabled {
                continue;
            }
            let cron = definition.get("cron").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
            let codeunit = definition.get("codeunit").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
            let procedure = definition.get("procedure").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
            if cron.is_empty() || codeunit.is_empty() || procedure.is_empty() {
                continue;
            }
            let stored_next = definition
                .get("next_run_at")
                .and_then(|v| v.as_str())
                .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
                .map(|t| t.with_timezone(&Utc));
            if let Some(next) = stored_next {
                if now < next {
                    continue;
                }
            }
            let Some(upcoming) = next_cron_after(&cron, now) else {
                tracing::warn!(target: "bos::jobs", job = %name, cron = %cron, "job cron could not be scheduled");
                continue;
            };
            if !cron_matches(&cron, now) {
                write_next_run(&pool, object_id, &mut definition, upcoming).await?;
                continue;
            }

            let mut tx = pool.begin().await?;
            let claimed: Option<Uuid> = sqlx::query_scalar(
                r#"UPDATE "_bos_meta_objects"
                   SET definition = jsonb_set(COALESCE(definition, '{}'::jsonb), '{next_run_at}', to_jsonb($2::text), true),
                       updated_at = NOW()
                   WHERE object_id = $1
                     AND (
                       definition->>'next_run_at' IS NULL
                       OR (definition->>'next_run_at')::timestamptz <= NOW()
                     )
                   RETURNING object_id"#,
            )
            .bind(object_id)
            .bind(upcoming.to_rfc3339())
            .fetch_optional(&mut *tx)
            .await?;
            if claimed.is_none() {
                tx.rollback().await?;
                continue;
            }
            // Resolve tenant & company context from job definition or active platform default
            let mut tenant_id = definition
                .get("tenant_id")
                .and_then(|v| v.as_str())
                .and_then(|s| Uuid::parse_str(s.trim()).ok())
                .unwrap_or_else(Uuid::nil);
            if tenant_id.is_nil() {
                tenant_id = sqlx::query_scalar::<_, Uuid>(
                    crate::auth_guard::SQL_SELECT_PREFERRED_ACTIVE_TENANT,
                )
                .fetch_optional(&mut *tx)
                .await?
                .unwrap_or_else(Uuid::nil);
            }

            let mut company_id = definition
                .get("company_id")
                .and_then(|v| v.as_str())
                .and_then(|s| Uuid::parse_str(s.trim()).ok())
                .unwrap_or_else(Uuid::nil);
            if company_id.is_nil() {
                company_id = if !tenant_id.is_nil() {
                    sqlx::query_scalar::<_, Uuid>(
                        r#"SELECT company_id FROM "_bos_companies" WHERE is_active = true AND tenant_id = $1 ORDER BY created_at LIMIT 1"#,
                    )
                    .bind(tenant_id)
                    .fetch_optional(&mut *tx)
                    .await?
                    .unwrap_or_else(Uuid::nil)
                } else {
                    sqlx::query_scalar::<_, Uuid>(
                        r#"SELECT company_id FROM "_bos_companies" WHERE is_active = true ORDER BY created_at LIMIT 1"#,
                    )
                    .fetch_optional(&mut *tx)
                    .await?
                    .unwrap_or_else(Uuid::nil)
                };
            }

            let job_id = Uuid::now_v7();
            sqlx::query(
                r#"INSERT INTO "_bos_job_queue" (
                       "job_id", "tenant_id", "company_id", "user_id", "roles", "idempotency_key",
                       "job_type", "codeunit_name", "method_name", "payload", "chunk_size", "status"
                   ) VALUES ($1, $2, $3, $4, '["admin"]'::jsonb, $5, 'scheduled', $6, $7, '{}'::jsonb, 1, 'ready')"#,
            )
            .bind(job_id)
            .bind(tenant_id)
            .bind(company_id)
            .bind(Uuid::nil())
            .bind(format!("{name}:{}", upcoming.to_rfc3339()))
            .bind(&codeunit)
            .bind(&procedure)
            .execute(&mut *tx)
            .await?;
            tx.commit().await?;
            enqueued += 1;
        }
        Ok(enqueued)
    }
}

async fn write_next_run(
    pool: &sqlx::PgPool,
    object_id: Uuid,
    definition: &mut serde_json::Value,
    upcoming: DateTime<Utc>,
) -> Result<(), RuntimeError> {
    if let Some(map) = definition.as_object_mut() {
        map.insert("next_run_at".to_string(), serde_json::Value::String(upcoming.to_rfc3339()));
    }
    sqlx::query(
        r#"UPDATE "_bos_meta_objects"
           SET definition = jsonb_set(COALESCE(definition, '{}'::jsonb), '{next_run_at}', to_jsonb($2::text), true),
               updated_at = NOW()
           WHERE object_id = $1
             AND (definition->>'next_run_at' IS NULL OR (definition->>'next_run_at')::timestamptz <= NOW())"#,
    )
    .bind(object_id)
    .bind(upcoming.to_rfc3339())
    .execute(pool)
    .await?;
    Ok(())
}

#[derive(Debug, Clone, Copy)]
struct CronSchedule {
    minutes: u64,
    hours: u32,
    days: u32,
    months: u16,
    dows: u8,
}

impl CronSchedule {
    fn parse(cron: &str) -> Option<Self> {
        let fields: Vec<&str> = cron.split_whitespace().collect();
        if fields.len() != 5 {
            return None;
        }
        let minutes = parse_field_mask(fields[0], 0, 59, false)?;
        let hours = parse_field_mask(fields[1], 0, 23, false)? as u32;
        let days = parse_field_mask(fields[2], 1, 31, false)? as u32;
        let months = parse_field_mask(fields[3], 1, 12, false)? as u16;
        let dows = parse_field_mask(fields[4], 0, 6, true)? as u8;
        if minutes == 0 || hours == 0 || days == 0 || months == 0 || dows == 0 {
            return None;
        }
        Some(Self {
            minutes,
            hours,
            days,
            months,
            dows,
        })
    }

    fn matches(&self, when: DateTime<Utc>) -> bool {
        let dow = when.weekday().num_days_from_sunday();
        (self.minutes & (1u64 << when.minute())) != 0
            && (self.hours & (1u32 << when.hour())) != 0
            && (self.days & (1u32 << when.day())) != 0
            && (self.months & (1u16 << when.month())) != 0
            && (self.dows & (1u8 << dow)) != 0
    }

    fn next_after(&self, after: DateTime<Utc>) -> Option<DateTime<Utc>> {
        let mut cursor = (after + chrono::Duration::minutes(1))
            .with_second(0)?
            .with_nanosecond(0)?;
        let limit_year = after.year() + 8;

        while cursor.year() <= limit_year {
            let month = cursor.month();
            if (self.months & (1u16 << month)) == 0 {
                let (next_year, next_month) = if month == 12 {
                    (cursor.year() + 1, 1)
                } else {
                    (cursor.year(), month + 1)
                };
                cursor = Utc
                    .with_ymd_and_hms(next_year, next_month, 1, 0, 0, 0)
                    .single()?;
                continue;
            }

            let day = cursor.day();
            let dow = cursor.weekday().num_days_from_sunday();
            if (self.days & (1u32 << day)) == 0 || (self.dows & (1u8 << dow)) == 0 {
                let next_date = cursor.date_naive().succ_opt()?;
                cursor = next_date.and_hms_opt(0, 0, 0)?.and_utc();
                continue;
            }

            let hour = cursor.hour();
            if (self.hours & (1u32 << hour)) == 0 {
                cursor = (cursor.date_naive().and_hms_opt(hour, 0, 0)?
                    + chrono::Duration::hours(1))
                .and_utc();
                continue;
            }

            let minute = cursor.minute();
            if (self.minutes & (1u64 << minute)) == 0 {
                let remaining = self.minutes >> (minute + 1);
                if remaining != 0 {
                    let delta = remaining.trailing_zeros() + 1;
                    cursor += chrono::Duration::minutes(i64::from(delta));
                } else {
                    cursor += chrono::Duration::minutes(i64::from(60 - minute));
                    continue;
                }
            }

            return Some(cursor);
        }
        None
    }
}

fn parse_field_mask(field: &str, min: u32, max: u32, is_dow: bool) -> Option<u64> {
    if field == "*" {
        let mut mask = 0u64;
        for v in min..=max {
            mask |= 1u64 << v;
        }
        return Some(mask);
    }
    let mut mask = 0u64;
    for part in field.split(',') {
        let part = part.trim();
        if let Some(step) = part.strip_prefix("*/") {
            let n = step.parse::<u32>().ok()?;
            if n == 0 {
                return None;
            }
            for v in min..=max {
                if v % n == 0 {
                    mask |= 1u64 << v;
                }
            }
            continue;
        }
        if let Some((lo_s, hi_s)) = part.split_once('-') {
            let lo = lo_s.parse::<u32>().ok()?;
            let hi = hi_s.parse::<u32>().ok()?;
            let upper = if is_dow && hi == 7 { 7 } else { hi.min(max) };
            for v in lo.max(min)..=upper {
                let bit = if is_dow && v == 7 { 0 } else { v };
                if bit <= max {
                    mask |= 1u64 << bit;
                }
            }
            continue;
        }
        let val = part.parse::<u32>().ok()?;
        let bit = if is_dow && val == 7 { 0 } else { val };
        if bit >= min && bit <= max {
            mask |= 1u64 << bit;
        }
    }
    Some(mask)
}

pub fn cron_matches(cron: &str, when: DateTime<Utc>) -> bool {
    CronSchedule::parse(cron).is_some_and(|sched| sched.matches(when))
}

pub fn next_cron_after(cron: &str, after: DateTime<Utc>) -> Option<DateTime<Utc>> {
    CronSchedule::parse(cron)?.next_after(after)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nightly_cron_matches_only_two_am() {
        let at_two = chrono::TimeZone::with_ymd_and_hms(&Utc, 2026, 11, 12, 2, 0, 30).unwrap();
        let at_three = chrono::TimeZone::with_ymd_and_hms(&Utc, 2026, 11, 12, 3, 0, 0).unwrap();
        assert!(cron_matches("0 2 * * *", at_two));
        assert!(!cron_matches("0 2 * * *", at_three));
        let next = next_cron_after("0 2 * * *", at_two).unwrap();
        assert_eq!(next.hour(), 2);
        assert_eq!(next.minute(), 0);
        assert!(next > at_two);
    }

    #[test]
    fn cron_handles_step_ranges_and_invalid_expressions() {
        let t = chrono::TimeZone::with_ymd_and_hms(&Utc, 2026, 12, 31, 23, 45, 0).unwrap();
        assert!(cron_matches("*/15 23 31 12 *", t));
        assert!(!cron_matches("invalid cron", t));
        assert!(next_cron_after("invalid cron", t).is_none());

        let next_year = next_cron_after("0 0 1 1 *", t).unwrap();
        assert_eq!(next_year.year(), 2027);
        assert_eq!(next_year.month(), 1);
        assert_eq!(next_year.day(), 1);
    }

    #[test]
    fn fast_bitmask_cron_handles_leap_day_and_weekday_jumps() {
        // Leap day: from March 1, 2026 jump cleanly across multiple years to Feb 29, 2028
        let start = chrono::TimeZone::with_ymd_and_hms(&Utc, 2026, 3, 1, 0, 0, 0).unwrap();
        let next_leap = next_cron_after("15 4 29 2 *", start).unwrap();
        assert_eq!(next_leap.year(), 2028);
        assert_eq!(next_leap.month(), 2);
        assert_eq!(next_leap.day(), 29);
        assert_eq!(next_leap.hour(), 4);
        assert_eq!(next_leap.minute(), 15);

        // Sunday cron using day-of-week 0 (2026-11-24 is Tuesday -> next Sunday is 2026-11-29)
        let tue = chrono::TimeZone::with_ymd_and_hms(&Utc, 2026, 11, 24, 12, 0, 0).unwrap();
        let next_sun = next_cron_after("30 9 * * 0", tue).unwrap();
        assert_eq!(next_sun.year(), 2026);
        assert_eq!(next_sun.month(), 11);
        assert_eq!(next_sun.day(), 29);
        assert_eq!(next_sun.hour(), 9);
        assert_eq!(next_sun.minute(), 30);

        // Range + comma list inside the same hour
        let at = chrono::TimeZone::with_ymd_and_hms(&Utc, 2026, 6, 10, 8, 12, 0).unwrap();
        let next_list = next_cron_after("5,20-25 8 * * *", at).unwrap();
        assert_eq!(next_list.hour(), 8);
        assert_eq!(next_list.minute(), 20);
    }
}
