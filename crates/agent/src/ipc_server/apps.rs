//! App actions: quitting a blocked app, recategorising, discovery.

use super::*;

/// "Close" on the block screen: end the app's process tree. Only ever a
/// deliberate choice by the person; `auth` decides whether it needs the PIN.
pub(super) fn close_apps(ctx: &Ctx, account: AccountId, app_id: i64) -> Response {
    let db = lock_db(&ctx.db);
    let Some(record) = db.app_record(app_id).ok().flatten() else {
        return Response::Error {
            code: ErrorCode::NotFound,
            message: format!("app {app_id} not found"),
        };
    };
    let key: AppKey = record.key;
    drop(db);

    let mut processes = lock_recover(&ctx.processes, "process controller");
    let pids = match processes.find_processes(&key) {
        Ok(pids) => pids,
        Err(e) => return error_internal(format!("find processes: {e}")),
    };
    for pid in pids {
        if let Err(e) = processes.terminate(pid) {
            tracing::warn!(pid, error = %e, "terminate failed (process may have exited)");
        }
    }
    drop(processes);

    let db = lock_db(&ctx.db);
    let _ = db.clear_block(account, SubjectRef::App(app_id));
    accepted(ctx.clock.now_utc())
}

pub(super) fn categorize(ctx: &Ctx, app_id: i64, primary: Option<i64>, tags: &[i64]) -> Response {
    let mut db = lock_db(&ctx.db);
    match primary {
        Some(p) => match db.set_app_categories(app_id, p, tags, true) {
            Ok(()) => accepted(ctx.clock.now_utc()),
            Err(e) => error_internal(format!("categorise: {e}")),
        },
        None => {
            // Back to automatic: hand the app to the classifier and sort it now.
            let uncat = match db.category_id("uncategorized") {
                Ok(id) => id,
                Err(e) => return error_internal(format!("missing uncategorized category: {e}")),
            };
            let reset = db
                .set_app_categories(app_id, uncat, &[], false)
                .map_err(anyhow::Error::from)
                .and_then(|()| crate::sorting::classify_app(&mut db, app_id));
            match reset {
                Ok(()) => accepted(ctx.clock.now_utc()),
                Err(e) => error_internal(format!("categorise: {e}")),
            }
        }
    }
}

pub(super) fn register_discovered_apps(
    ctx: &Ctx,
    apps: Vec<st_ipc::DiscoveredAppDto>,
    now: DateTime<Utc>,
) -> Response {
    let mut db = lock_db(&ctx.db);
    let default_category = match db.category_id("uncategorized") {
        Ok(id) => id,
        Err(e) => return error_internal(format!("missing uncategorized category: {e}")),
    };

    let mut registered_count = 0usize;
    for app in apps {
        let app_id = match db.upsert_app(
            &app.key,
            &app.display_name,
            app.publisher.as_deref(),
            default_category,
            now,
        ) {
            Ok(id) => id,
            Err(e) => {
                tracing::warn!(key = %app.key.to_db_string(), error = %e, "failed to upsert discovered app");
                continue;
            }
        };
        registered_count += 1;

        if let Err(e) = crate::sorting::classify_with_new_facts(&mut db, app_id) {
            tracing::warn!(app = app_id, error = %e, "could not sort a discovered app");
        }
    }

    tracing::debug!(
        count = registered_count,
        "proactively registered discovered apps in catalog"
    );
    accepted(now)
}
