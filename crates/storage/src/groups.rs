//! The apps each budget holds (docs/adr/0008-budgets-as-app-groups.md):
//! `app_groups`, the categories a group follows (`group_categories`) and
//! the apps added or left out by hand (`group_apps`).
//!
//! A group lives as long as a limit or a queued change names it; removing a
//! budget removes its group ([`Db::delete_unused_groups`]).

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use rusqlite::{params, OptionalExtension, Transaction};
use st_core::limits::Members;
use st_core::model::GroupId;

use super::{Db, Result, StorageError};

/// One budget's group: its own name, if any, and who it holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupRow {
    pub id: GroupId,
    /// `None` means the UI names it from what it holds.
    pub name: Option<String>,
    pub members: Members,
}

/// Replace a group's members. A category or app that no longer exists
/// (deleted since the editor loaded) is skipped rather than failing the
/// whole change.
fn write_members(tx: &Transaction<'_>, id: GroupId, members: &Members) -> Result<()> {
    tx.execute(
        "DELETE FROM group_categories WHERE group_id = ?1",
        params![id],
    )?;
    tx.execute("DELETE FROM group_apps WHERE group_id = ?1", params![id])?;
    for category in &members.categories {
        tx.execute(
            "INSERT OR IGNORE INTO group_categories (group_id, category_id)
             SELECT ?1, ?2 WHERE EXISTS (SELECT 1 FROM categories WHERE id = ?2)",
            params![id, category],
        )?;
    }
    // Added first, then left out: an app in both ends up left out, as
    // `Members::holds` reads it.
    for (apps, included) in [(&members.added, 1), (&members.left_out, 0)] {
        for app in apps {
            tx.execute(
                "INSERT INTO group_apps (group_id, app_id, included)
                 SELECT ?1, ?2, ?3 WHERE EXISTS (SELECT 1 FROM apps WHERE id = ?2)
                 ON CONFLICT (group_id, app_id) DO UPDATE SET included = excluded.included",
                params![id, app, included],
            )?;
        }
    }
    Ok(())
}

fn clean_name(name: Option<&str>) -> Option<String> {
    name.map(str::trim)
        .filter(|n| !n.is_empty())
        .map(str::to_string)
}

impl Db {
    /// A new group holding `members`. Returns its id.
    pub fn create_group(
        &mut self,
        name: Option<&str>,
        members: &Members,
        now: DateTime<Utc>,
    ) -> Result<GroupId> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO app_groups (name, created_utc) VALUES (?1, ?2)",
            params![clean_name(name), now.to_rfc3339()],
        )?;
        let id = tx.last_insert_rowid();
        write_members(&tx, id, members)?;
        tx.commit()?;
        Ok(id)
    }

    /// Replace a group's name and members.
    pub fn set_group(&mut self, id: GroupId, name: Option<&str>, members: &Members) -> Result<()> {
        let tx = self.conn.transaction()?;
        let updated = tx.execute(
            "UPDATE app_groups SET name = ?2 WHERE id = ?1",
            params![id, clean_name(name)],
        )?;
        if updated == 0 {
            return Err(StorageError::GroupNotFound(id));
        }
        write_members(&tx, id, members)?;
        tx.commit()?;
        Ok(())
    }

    /// One group, or `None` if there is no such group.
    pub fn group(&self, id: GroupId) -> Result<Option<GroupRow>> {
        Ok(self.load_groups()?.remove(&id))
    }

    /// Every group, by id, with members in ascending id order.
    pub fn load_groups(&self) -> Result<BTreeMap<GroupId, GroupRow>> {
        let mut out: BTreeMap<GroupId, GroupRow> = BTreeMap::new();
        let mut stmt = self.conn.prepare("SELECT id, name FROM app_groups")?;
        for row in stmt.query_map([], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, Option<String>>(1)?))
        })? {
            let (id, name) = row?;
            out.insert(
                id,
                GroupRow {
                    id,
                    name,
                    members: Members::default(),
                },
            );
        }
        let mut stmt = self.conn.prepare(
            "SELECT group_id, category_id FROM group_categories ORDER BY group_id, category_id",
        )?;
        for row in stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))? {
            let (group, category) = row?;
            if let Some(g) = out.get_mut(&group) {
                g.members.categories.push(category);
            }
        }
        let mut stmt = self.conn.prepare(
            "SELECT group_id, app_id, included FROM group_apps ORDER BY group_id, app_id",
        )?;
        for row in stmt.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)? != 0,
            ))
        })? {
            let (group, app, included) = row?;
            if let Some(g) = out.get_mut(&group) {
                if included {
                    g.members.added.push(app);
                } else {
                    g.members.left_out.push(app);
                }
            }
        }
        Ok(out)
    }

    /// Whether a group exists.
    pub fn group_exists(&self, id: GroupId) -> Result<bool> {
        Ok(self
            .conn
            .query_row(
                "SELECT 1 FROM app_groups WHERE id = ?1",
                params![id],
                |_| Ok(()),
            )
            .optional()?
            .is_some())
    }

    /// Remove groups no limit or queued change names any more: what is left
    /// when a budget is deleted.
    pub fn delete_unused_groups(&self) -> Result<usize> {
        Ok(self.conn.execute(
            "DELETE FROM app_groups
             WHERE id NOT IN (SELECT target_id FROM limits WHERE target_type = 'group')
               AND id NOT IN (SELECT target_id FROM pending_limits WHERE target_type = 'group')",
            [],
        )?)
    }
}

#[cfg(test)]
mod tests {
    use st_core::limits::{Limit, LimitTarget};

    use super::*;
    use crate::testutil::now;

    #[test]
    fn groups_round_trip_and_left_out_wins_over_added() {
        let mut db = Db::open_in_memory().expect("open");
        let games = db.category_id("games").expect("games");
        let members = Members {
            categories: vec![games],
            added: vec![],
            left_out: vec![],
        };
        let id = db
            .create_group(Some("  "), &members, now())
            .expect("create");
        let row = db.group(id).expect("read").expect("exists");
        assert_eq!(row.name, None, "a blank name is no name");
        assert_eq!(row.members.categories, vec![games]);

        let uncat = db.category_id("uncategorized").expect("uncat");
        let app = db
            .upsert_app(
                &st_core::model::AppKey::windows_exe("C:\\x\\a.exe"),
                "A",
                None,
                uncat,
                now(),
            )
            .expect("app");
        let changed = Members {
            categories: vec![],
            added: vec![app],
            left_out: vec![app],
        };
        db.set_group(id, Some("Homework break"), &changed)
            .expect("set");
        let row = db.group(id).expect("read").expect("exists");
        assert_eq!(row.name.as_deref(), Some("Homework break"));
        assert!(row.members.added.is_empty());
        assert_eq!(row.members.left_out, vec![app]);

        assert!(matches!(
            db.set_group(999, None, &changed),
            Err(StorageError::GroupNotFound(999))
        ));
    }

    #[test]
    fn members_that_no_longer_exist_are_skipped() {
        let mut db = Db::open_in_memory().expect("open");
        let games = db.category_id("games").expect("games");
        let members = Members {
            categories: vec![games, 9_999],
            added: vec![8_888],
            left_out: vec![7_777],
        };
        let id = db.create_group(None, &members, now()).expect("create");
        let row = db.group(id).expect("read").expect("exists");
        assert_eq!(row.members.categories, vec![games]);
        assert!(row.members.added.is_empty());
        assert!(row.members.left_out.is_empty());
    }

    #[test]
    fn a_group_goes_when_nothing_names_it() {
        let mut db = Db::open_in_memory().expect("open");
        let kept = db
            .create_group(None, &Members::default(), now())
            .expect("kept");
        let dropped = db
            .create_group(None, &Members::default(), now())
            .expect("dropped");
        db.upsert_limit(&Limit::new(0, LimitTarget::Group(kept), 30), now())
            .expect("limit");
        assert_eq!(db.delete_unused_groups().expect("clean"), 1);
        assert!(db.group_exists(kept).unwrap());
        assert!(!db.group_exists(dropped).unwrap());
    }
}
