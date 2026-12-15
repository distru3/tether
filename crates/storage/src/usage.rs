//! Usage capture: raw foreground intervals and the daily rollup.
//!
//! WHY two tables for one fact: every dashboard query and limit check reads
//! `usage_daily` (O(days) rows) instead of aggregating `usage_intervals`
//! (O(samples)). `record_interval` writes both in one transaction so the
//! rollup can never drift from the raw data; [`Db::rollup_day`] exists only
//! as a repair path.

use rusqlite::params;
use st_core::daykey::DayKey;
use st_core::model::UsageInterval;

use crate::{subject_to_row, Db, Result};

impl Db {
    /// Persist a usage interval and fold it into the daily rollup atomically.
    pub fn record_interval(&mut self, interval: &UsageInterval) -> Result<()> {
        let (subject_type, subject_id) = subject_to_row(interval.subject);
        let secs = interval.duration_secs();

        let tx = self.conn.transaction()?;

        let account = interval.account.0;

        let updated = tx.execute(
            "UPDATE usage_intervals
             SET end_utc = ?5, duration_secs = duration_secs + ?6
             WHERE subject_type = ?1
               AND subject_id = ?2
               AND account_id = ?3
               AND end_utc = ?4",
            params![
                subject_type,
                subject_id,
                account,
                interval.start.to_rfc3339(),
                interval.end.to_rfc3339(),
                secs,
            ],
        )?;

        if updated == 0 {
            // `session_id` predates accounts and is kept only because shipped
            // migrations never change; it carries the account id as text.
            tx.execute(
                "INSERT INTO usage_intervals
                     (subject_type, subject_id, session_id, account_id, start_utc, end_utc,
                      duration_secs, day_key)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    subject_type,
                    subject_id,
                    account.to_string(),
                    account,
                    interval.start.to_rfc3339(),
                    interval.end.to_rfc3339(),
                    secs,
                    interval.day_key.0
                ],
            )?;
        }
        tx.execute(
            "INSERT INTO usage_daily (account_id, day_key, subject_type, subject_id, seconds)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(account_id, day_key, subject_type, subject_id)
             DO UPDATE SET seconds = seconds + excluded.seconds",
            params![account, interval.day_key.0, subject_type, subject_id, secs],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Rebuild the rollup for one day from raw intervals.
    ///
    /// Used by the repair command and after importing data; the rollup is
    /// otherwise maintained incrementally.
    pub fn rollup_day(&mut self, day: DayKey) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM usage_daily WHERE day_key = ?1", params![day.0])?;
        tx.execute(
            "INSERT INTO usage_daily (account_id, day_key, subject_type, subject_id, seconds)
             SELECT account_id, day_key, subject_type, subject_id, SUM(duration_secs)
             FROM usage_intervals
             WHERE day_key = ?1
             GROUP BY account_id, day_key, subject_type, subject_id",
            params![day.0],
        )?;
        tx.commit()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use chrono::{DateTime, Utc};
    use st_core::daykey::DayKey;
    use st_core::limits::{LimitTarget, Members, UsageSnapshot};
    use st_core::model::{AppKey, SubjectRef, UsageInterval};

    use super::*;
    use crate::testutil::{now, ACCT};

    fn interval_at(app_id: i64, secs: i64, day: DayKey, start: DateTime<Utc>) -> UsageInterval {
        UsageInterval {
            subject: SubjectRef::App(app_id),
            account: ACCT,
            start,
            end: start + chrono::Duration::seconds(secs),
            day_key: day,
        }
    }

    #[test]
    fn usage_rolls_up_per_app_category_and_total() {
        let mut db = Db::open_in_memory().expect("open");
        let day = DayKey(20260820);
        let social = db.category_id("social-media").expect("social");
        let shortform = db.category_id("short-form-video").expect("shortform");
        let uncat = db.category_id("uncategorized").expect("uncat");

        let tiktok = db
            .upsert_app(
                &AppKey::windows_exe("C:\\tiktok.exe"),
                "TikTok",
                None,
                uncat,
                now(),
            )
            .expect("app");
        db.set_app_categories(tiktok, social, &[shortform], true)
            .expect("classify");

        db.record_interval(&interval_at(tiktok, 600, day, now()))
            .expect("i1");
        db.record_interval(&interval_at(tiktok, 300, day, now()))
            .expect("i2");

        let group = |db: &mut Db, categories: Vec<i64>, added: Vec<i64>, left_out: Vec<i64>| {
            let members = Members {
                categories,
                added,
                left_out,
            };
            LimitTarget::Group(db.create_group(None, &members, now()).expect("group"))
        };
        let social_budget = group(&mut db, vec![social], vec![], vec![]);
        let tag_budget = group(&mut db, vec![shortform], vec![], vec![]);
        let both = group(&mut db, vec![social, shortform], vec![], vec![]);
        let without = group(&mut db, vec![social], vec![], vec![tiktok]);
        let by_hand = group(&mut db, vec![], vec![tiktok], vec![]);

        let snap = db.day_snapshot(ACCT, day).expect("snapshot");
        assert_eq!(snap.app_seconds(tiktok), 900);
        // Counts toward a budget by its primary category or a tag...
        assert_eq!(snap.seconds_used(&social_budget), 900);
        assert_eq!(snap.seconds_used(&tag_budget), 900);
        // ...once, even when it matches two followed categories...
        assert_eq!(snap.seconds_used(&both), 900);
        // ...not when left out, and when added by hand.
        assert_eq!(snap.seconds_used(&without), 0);
        assert_eq!(snap.seconds_used(&by_hand), 900);
        assert_eq!(snap.seconds_used(&LimitTarget::Total), 900);
    }

    #[test]
    fn never_block_apps_are_excluded_from_the_total() {
        let mut db = Db::open_in_memory().expect("open");
        let day = DayKey(20260820);
        let dev = db.category_id("development").expect("dev");
        let uncat = db.category_id("uncategorized").expect("uncat");

        let term = db
            .upsert_app(
                &AppKey::windows_exe("C:\\wt.exe"),
                "Terminal",
                None,
                uncat,
                now(),
            )
            .expect("app");
        db.set_app_categories(term, dev, &[], true)
            .expect("classify");
        db.record_interval(&interval_at(term, 3600, day, now()))
            .expect("i1");

        let snap = db.day_snapshot(ACCT, day).expect("snapshot");
        assert_eq!(snap.app_seconds(term), 3600);
        assert_eq!(snap.seconds_used(&LimitTarget::Total), 0);
    }

    #[test]
    fn rollup_rebuild_matches_incremental_totals() {
        let mut db = Db::open_in_memory().expect("open");
        let day = DayKey(20260820);
        let uncat = db.category_id("uncategorized").expect("uncat");
        let app = db
            .upsert_app(&AppKey::windows_exe("C:\\a.exe"), "A", None, uncat, now())
            .expect("app");

        db.record_interval(&interval_at(app, 120, day, now()))
            .expect("i1");
        db.record_interval(&interval_at(
            app,
            240,
            day,
            now() + chrono::Duration::minutes(5),
        ))
        .expect("i2");
        let before = db.day_snapshot(ACCT, day).expect("snap").app_seconds(app);

        db.rollup_day(day).expect("rebuild");
        let after = db.day_snapshot(ACCT, day).expect("snap").app_seconds(app);

        assert_eq!(before, 360);
        assert_eq!(after, before);
    }

    #[test]
    fn usage_intervals_are_coalesced_if_contiguous() {
        let mut db = Db::open_in_memory().expect("open");
        let day = DayKey(20260820);
        let uncat = db.category_id("uncategorized").expect("uncat");
        let app = db
            .upsert_app(&AppKey::windows_exe("C:\\a.exe"), "A", None, uncat, now())
            .expect("app");

        let t1 = now();
        let t2 = t1 + chrono::Duration::seconds(1);
        let t3 = t2 + chrono::Duration::seconds(1);
        let t4 = t3 + chrono::Duration::seconds(1);

        db.record_interval(&interval_at(app, 1, day, t1))
            .expect("i1");
        db.record_interval(&UsageInterval {
            subject: SubjectRef::App(app),
            account: ACCT,
            start: t2,
            end: t3,
            day_key: day,
        })
        .expect("i2");
        db.record_interval(&UsageInterval {
            subject: SubjectRef::App(app),
            account: ACCT,
            start: t3,
            end: t4,
            day_key: day,
        })
        .expect("i3");

        let summary = db.day_summary(ACCT, day).expect("summary");
        assert_eq!(
            summary.intervals.len(),
            1,
            "should be merged into 1 interval"
        );
        assert_eq!(summary.intervals[0].duration_seconds, 3);
    }
}
