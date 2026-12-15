//! Putting apps in categories with `st_core::classify`
//! (docs/adr/0007-app-categorization.md).
//!
//! Every path that meets an app (a usage report, discovery, a reset to
//! automatic, startup) comes through [`classify_app`], so they all agree.
//! An app a person sorted is never touched. Each placement is stored with
//! the rule that made it and the app list's version; when a new build ships
//! a better list, [`classify_stale`] sorts again at startup everything the
//! old list placed.

use st_core::category::UNCATEGORIZED_SLUG;
use st_core::classify::{self, table_version};
use st_storage::Db;

/// Place one app with the current app list. A miss sends it back to
/// Uncategorized, so an app an older, looser rule misplaced is corrected.
pub fn classify_app(db: &mut Db, app_id: i64) -> anyhow::Result<()> {
    let Some(record) = db.app_record(app_id)? else {
        return Ok(());
    };
    if record.user_classified {
        return Ok(());
    }
    let version = table_version();
    match classify::classify(
        &record.key,
        Some(&record.display_name),
        record.publisher.as_deref(),
    ) {
        Some(found) => {
            let primary = db.category_id(found.primary)?;
            let mut tags = Vec::with_capacity(found.tags.len());
            for tag in found.tags {
                tags.push(db.category_id(tag)?);
            }
            db.apply_classification(
                app_id,
                primary,
                &tags,
                found.source.as_str(),
                version,
                found.display_name,
            )?;
            tracing::debug!(app = %record.key, category = found.primary, by = found.source.as_str(), "sorted app");
        }
        None => {
            let uncategorized = db.category_id(UNCATEGORIZED_SLUG)?;
            db.apply_classification(app_id, uncategorized, &[], "none", version, None)?;
        }
    }
    Ok(())
}

/// Sort an app unless the current app list already has.
pub fn classify_if_due(db: &mut Db, app_id: i64) -> anyhow::Result<()> {
    if db.needs_classification(app_id, table_version())? {
        classify_app(db, app_id)?;
    }
    Ok(())
}

/// Sort an app after learning more about it (its real name or publisher,
/// from discovery or the session helper): sort it if due, and again when
/// what is now known places it somewhere other than where it is. Writes
/// nothing when the answer is unchanged, so repeated announcements are cheap.
pub fn classify_with_new_facts(db: &mut Db, app_id: i64) -> anyhow::Result<()> {
    if db.needs_classification(app_id, table_version())? {
        return classify_app(db, app_id);
    }
    let Some(record) = db.app_record(app_id)? else {
        return Ok(());
    };
    if record.user_classified {
        return Ok(());
    }
    let Some(found) = classify::classify(
        &record.key,
        Some(&record.display_name),
        record.publisher.as_deref(),
    ) else {
        return Ok(());
    };
    let moved = db.category_id(found.primary)? != record.primary_category
        || db.classified_by(app_id)? != found.source.as_str()
        || found.display_name.is_some_and(|n| n != record.display_name);
    if moved {
        classify_app(db, app_id)?;
    }
    Ok(())
}

/// Sort again every app the current app list has not seen (after an
/// upgrade, or on the first start with migration 0007). Returns how many.
pub fn classify_stale(db: &mut Db) -> anyhow::Result<usize> {
    let ids = db.apps_to_classify(table_version())?;
    for id in &ids {
        if let Err(e) = classify_app(db, *id) {
            tracing::warn!(app = id, error = %e, "could not sort an app");
        }
    }
    Ok(ids.len())
}

#[cfg(test)]
mod tests {
    use chrono::Utc;
    use st_core::model::AppKey;

    use super::*;

    fn category_of(db: &Db, id: i64) -> String {
        let record = db.app_record(id).expect("read").expect("app");
        db.list_categories()
            .expect("categories")
            .into_iter()
            .find(|c| c.id == record.primary_category)
            .expect("category")
            .slug
    }

    #[test]
    fn apps_are_sorted_named_and_resorted_but_a_persons_choice_stays() {
        let mut db = Db::open_in_memory().expect("db");
        let uncat = db.category_id(UNCATEGORIZED_SLUG).expect("uncat");
        let chrome = db
            .upsert_app(
                &AppKey::windows_exe("C:\\x\\chrome.exe"),
                "chrome.exe",
                None,
                uncat,
                Utc::now(),
            )
            .expect("chrome");
        let mystery = db
            .upsert_app(
                &AppKey::windows_exe("C:\\x\\mystery.exe"),
                "mystery.exe",
                None,
                uncat,
                Utc::now(),
            )
            .expect("mystery");
        // An older, looser rule had put this one in Games.
        let games = db.category_id("games").expect("games");
        db.apply_classification(mystery, games, &[], "publisher", "old-list", None)
            .expect("old");
        let mine = db
            .upsert_app(
                &AppKey::windows_exe("C:\\x\\spotify.exe"),
                "Spotify",
                None,
                uncat,
                Utc::now(),
            )
            .expect("spotify");
        db.set_app_categories(mine, games, &[], true)
            .expect("a person's choice");

        assert_eq!(
            classify_stale(&mut db).expect("sort"),
            2,
            "the person's app is not due"
        );
        assert_eq!(category_of(&db, chrome), "browsers");
        assert_eq!(
            db.app_record(chrome).unwrap().unwrap().display_name,
            "Google Chrome"
        );
        assert_eq!(db.classified_by(chrome).unwrap(), "signature");
        assert_eq!(
            category_of(&db, mystery),
            UNCATEGORIZED_SLUG,
            "the old guess is corrected"
        );
        assert_eq!(category_of(&db, mine), "games", "never overrides a person");
        assert_eq!(db.classified_by(mine).unwrap(), "user");

        assert_eq!(
            classify_stale(&mut db).expect("again"),
            0,
            "nothing is due twice"
        );
        assert!(!db.needs_classification(chrome, table_version()).unwrap());
    }

    #[test]
    fn a_report_does_not_rename_an_app_back_to_its_file_name() {
        let db = Db::open_in_memory().expect("db");
        let uncat = db.category_id(UNCATEGORIZED_SLUG).expect("uncat");
        let key = AppKey::windows_exe("C:\\x\\obsidian.exe");
        let id = db
            .upsert_app(&key, "Obsidian", Some("Dynalist Inc."), uncat, Utc::now())
            .expect("found");
        db.upsert_app(&key, "obsidian.exe", None, uncat, Utc::now())
            .expect("reported");
        let record = db.app_record(id).unwrap().unwrap();
        assert_eq!(record.display_name, "Obsidian");
        assert_eq!(record.publisher.as_deref(), Some("Dynalist Inc."));
    }

    #[test]
    fn learning_a_publisher_sorts_an_app_the_file_name_could_not() {
        let mut db = Db::open_in_memory().expect("db");
        let uncat = db.category_id(UNCATEGORIZED_SLUG).expect("uncat");
        let key = AppKey::windows_exe("C:\\x\\riftclient.exe");
        let id = db
            .upsert_app(&key, "riftclient.exe", None, uncat, Utc::now())
            .expect("reported");
        classify_with_new_facts(&mut db, id).expect("sort");
        assert_eq!(category_of(&db, id), UNCATEGORIZED_SLUG);

        db.upsert_app(
            &key,
            "Rift Client",
            Some("Riot Games, Inc."),
            uncat,
            Utc::now(),
        )
        .expect("announced");
        classify_with_new_facts(&mut db, id).expect("sort again");
        assert_eq!(category_of(&db, id), "games");
        assert_eq!(db.classified_by(id).unwrap(), "publisher");
        assert_eq!(
            db.app_record(id).unwrap().unwrap().display_name,
            "Rift Client"
        );
    }
}
