//! Ordered schema migrations.
//!
//! WHY a hand-rolled list instead of a migration crate: the schema is small,
//! and `PRAGMA user_version` is atomic with the migration's transaction, so
//! the whole mechanism fits in twenty lines we can audit. Append only; never
//! edit a shipped migration, or an upgraded install will silently diverge
//! from a fresh one.

use crate::{Db, Result};

/// Ordered migrations keyed by the `user_version` they produce.
pub(crate) const MIGRATIONS: &[(i64, &str)] = &[
    (1, include_str!("../migrations/0001_init.sql")),
    (2, include_str!("../migrations/0002_pending_limits.sql")),
    (
        3,
        include_str!("../migrations/0003_total_target_uniqueness.sql"),
    ),
    (4, include_str!("../migrations/0004_wall_clock_timers.sql")),
    (5, include_str!("../migrations/0005_block_reasons.sql")),
    (6, include_str!("../migrations/0006_accounts.sql")),
    (
        7,
        include_str!("../migrations/0007_classification_source.sql"),
    ),
    (8, include_str!("../migrations/0008_budget_groups.sql")),
];

impl Db {
    /// Apply every migration newer than the database's `user_version`.
    ///
    /// Each migration runs in its own transaction together with the version
    /// bump, so a crash halfway leaves either the old schema or the new one,
    /// never a mixture.
    pub(crate) fn migrate(&mut self) -> Result<()> {
        let current: i64 = self
            .conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))?;

        for (version, sql) in MIGRATIONS {
            if *version <= current {
                continue;
            }
            let tx = self.conn.transaction()?;
            tx.execute_batch(sql)?;
            tx.pragma_update(None, "user_version", *version)?;
            tx.commit()?;
            tracing::info!(version, "applied migration");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use rusqlite::Connection;

    use super::MIGRATIONS;
    use crate::Db;

    /// A unique temp directory per test; no `tempfile` dependency wanted.
    fn temp_dir(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("st-storage-test-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn migrations_and_seed_are_idempotent() {
        let mut db = Db::open_in_memory().expect("open");
        db.seed_builtin_categories().expect("reseed");
        let count: i64 = db
            .conn()
            .query_row("SELECT COUNT(*) FROM categories", [], |r| r.get(0))
            .expect("count");
        assert_eq!(count as usize, st_core::category::BUILTIN_CATEGORIES.len());
    }

    /// An install upgraded on disk must end up at the latest version without
    /// losing pre-existing rows. This exercises the real `Db::open` path —
    /// every other test uses an already-migrated in-memory database, which
    /// would never notice a broken upgrade.
    #[test]
    fn file_db_upgrade_applies_pending_migrations_and_preserves_data() {
        let dir = temp_dir("upgrade");
        let path = dir.join("upgrade.db");

        // Build a v1-schema database by applying only the first migration,
        // then write a row that has to survive the upgrade.
        {
            let conn = Connection::open(&path).expect("create legacy db");
            conn.execute_batch(MIGRATIONS[0].1).expect("apply v1 only");
            conn.pragma_update(None, "user_version", 1).expect("v1");
            conn.execute(
                "INSERT INTO categories (slug, name, kind, color, builtin)
                 VALUES ('legacy-slug', 'Legacy', 'limitable', '#123456', 0)",
                [],
            )
            .expect("seed legacy row");
        }

        let db = Db::open(&path).expect("reopen and upgrade");

        let version: i64 = db
            .conn()
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .expect("version");
        assert_eq!(
            version,
            MIGRATIONS[MIGRATIONS.len() - 1].0,
            "upgrade must reach the latest migration"
        );

        // The 0002 table now exists and is empty but usable.
        let pending: i64 = db
            .conn()
            .query_row("SELECT COUNT(*) FROM pending_limits", [], |r| r.get(0))
            .expect("pending_limits must exist after upgrade");
        assert_eq!(pending, 0);

        // Pre-upgrade data survived, and the bootstrap seed still ran.
        let legacy = db.category_id("legacy-slug").expect("legacy row survives");
        assert!(legacy > 0);
        assert!(db.category_id("uncategorized").is_ok(), "builtins seeded");

        drop(db);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Regression for the duplicate-total-orders bug: 0001/0002's UNIQUE
    /// constraints never fired for `target_id IS NULL`, so installs could
    /// carry several rows for the total target. The 0003 upgrade must
    /// collapse them to the oldest and install an index that keeps it that
    /// way.
    #[test]
    fn upgrade_collapses_duplicate_total_orders_into_one() {
        let dir = temp_dir("total-dedupe");
        let path = dir.join("dupes.db");

        {
            let conn = Connection::open(&path).expect("create v2 db");
            conn.execute_batch(MIGRATIONS[0].1).expect("v1 schema");
            conn.execute_batch(MIGRATIONS[1].1).expect("v2 schema");
            conn.pragma_update(None, "user_version", 2).expect("v2");
            for minutes in [60, 45, 45] {
                conn.execute(
                    "INSERT INTO limits (target_type, target_id, default_minutes,
                                          weekday_minutes, enabled, created_utc)
                     VALUES ('total', NULL, ?1, '[null,null,null,null,null,null,null]', 1,
                             '2026-08-20T09:00:00Z')",
                    [minutes],
                )
                .expect("seed total row");
            }
        }

        let db = Db::open(&path).expect("reopen and upgrade");
        let limits = db.load_limits().expect("load after upgrade");
        assert_eq!(limits.len(), 1, "duplicates collapsed to the oldest");
        assert_eq!(limits[0].default_minutes, 60, "oldest row wins");

        // The new expression index makes a fresh total INSERT a conflict —
        // which the writer resolves by updating, not duplicating.
        use st_core::limits::{Limit, LimitTarget};
        db.upsert_limit(
            &Limit::new(0, LimitTarget::Total, 30),
            crate::testutil::now(),
        )
        .expect("upsert over the survivor");
        let limits = db.load_limits().expect("reload");
        assert_eq!(limits.len(), 1);
        assert_eq!(limits[0].default_minutes, 30);

        let version: i64 = db
            .conn()
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .expect("version");
        assert_eq!(version, MIGRATIONS[MIGRATIONS.len() - 1].0);

        drop(db);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 0008 turns every app and category limit into a budget group that
    /// limits the same apps, and moves queued changes and extra time with it.
    #[test]
    fn upgrade_turns_limits_into_groups_that_limit_the_same_apps() {
        let dir = temp_dir("budget-groups");
        let path = dir.join("v7.db");
        {
            let conn = Connection::open(&path).expect("create v7 db");
            for (_, sql) in &MIGRATIONS[..7] {
                conn.execute_batch(sql).expect("schema");
            }
            conn.pragma_update(None, "user_version", 7).expect("v7");
            conn.execute_batch(
                "INSERT INTO categories (id, slug, name, kind, color, builtin)
                   VALUES (40, 'games', 'Games', 'limitable', '#000000', 1);
                 INSERT INTO apps (id, app_key, display_name, primary_category_id,
                                   first_seen_utc, last_seen_utc)
                   VALUES (9, 'win-exe:c:\\x\\tiktok.exe', 'TikTok', 40,
                           '2026-08-20T09:00:00Z', '2026-08-20T09:00:00Z');
                 INSERT INTO limits (id, target_type, target_id, default_minutes, created_utc)
                   VALUES (1, 'category', 40, 60, '2026-08-20T09:00:00Z'),
                          (2, 'app', 9, 15, '2026-08-20T09:00:00Z'),
                          (3, 'total', NULL, 180, '2026-08-20T09:00:00Z');
                 INSERT INTO pending_limits (target_type, target_id, action, default_minutes,
                                             weekday_minutes, enabled, effective_from_utc)
                   VALUES ('category', 40, 'update', 90,
                           '[null,null,null,null,null,null,null]', 1, '2026-08-21T09:00:00Z'),
                          ('app', 77, 'delete', NULL, NULL, NULL, '2026-08-21T09:00:00Z');
                 INSERT INTO overrides (target_type, target_id, day_key, granted_secs,
                                        granted_utc, account_id)
                   VALUES ('app', 9, 20260820, 600, '2026-08-20T09:00:00Z', 0);",
            )
            .expect("seed v7 limits");
        }

        let db = Db::open(&path).expect("upgrade");
        use st_core::limits::LimitTarget;
        let limits = db.load_limits().expect("limits");
        assert_eq!(limits.len(), 3);
        let by_id = |id: i64| limits.iter().find(|l| l.id == id).expect("limit");
        assert_eq!(by_id(1).target, LimitTarget::Group(1));
        assert_eq!(by_id(1).members.categories, vec![40]);
        assert_eq!(by_id(1).default_minutes, 60);
        assert_eq!(by_id(2).target, LimitTarget::Group(2));
        assert_eq!(by_id(2).members.added, vec![9]);
        assert_eq!(by_id(3).target, LimitTarget::Total);

        let pending = db.list_pending_limits().expect("pending");
        assert_eq!(
            pending.len(),
            1,
            "a change for a target with no limit is dropped"
        );
        assert_eq!(pending[0].target, Some(LimitTarget::Group(1)));
        assert_eq!(pending[0].default_minutes, Some(90));

        let target: (String, Option<i64>) = db
            .conn()
            .query_row("SELECT target_type, target_id FROM overrides", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .expect("override");
        assert_eq!(target, ("group".to_string(), Some(2)));

        drop(db);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
