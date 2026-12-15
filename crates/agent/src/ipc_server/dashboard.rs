//! Read-only queries: status, day/week summaries, catalog, blocked apps.
//! Usage and blocks are per account (docs/adr/0005-per-account-usage.md).

use super::*;

pub(super) fn status_response(ctx: &Ctx, caller: Caller) -> Response {
    let (pin_configured, family_dns_enabled, account) = {
        let db = lock_db(&ctx.db);
        let pin = db.pin_hash().ok().flatten().is_some();
        let family_dns = db.setting("family_dns_enabled").ok().flatten().as_deref() == Some("true");
        let account = caller.account.and_then(|id| {
            db.list_accounts()
                .ok()?
                .into_iter()
                .find(|a| a.id == id)
                .map(|row| account_dto(row, Some(id)))
        });
        (pin, family_dns, account)
    };
    // Truthful tracking: reports arriving recently mean the session helper is
    // alive; otherwise only the legacy self-sampling fallback counts.
    let tracking_available = ctx.status.self_sampling
        || ctx
            .live
            .reported_within(RECENT_REPORT_SECS, ctx.clock.now_utc());

    let policy = read_recover(&ctx.policy, "policy");
    Response::Status(StatusDto {
        agent_version: ctx.status.agent_version.clone(),
        tracker_backend: ctx.status.tracker_backend.clone(),
        enforcement_backend: ctx.status.enforcement_backend.clone(),
        filter_backend: ctx.status.filter_backend.clone(),
        tracking_available,
        blocks_encrypted_dns: ctx.status.blocks_encrypted_dns,
        strict_mode: policy.strict_mode,
        pin_configured,
        show_hud_overlay: policy.show_hud_overlay,
        show_hud_in_fullscreen: policy.show_hud_in_fullscreen,
        hud_peek_hotkey: policy.hud_peek_hotkey.clone(),
        alert_volume: policy.alert_volume,
        limit_cooldown_hours: policy.limit_cooldown_hours,
        day_start_minutes: policy.day_start_minutes,
        idle_threshold_secs: policy.idle_threshold_secs,
        path_level: false,
        wildcard_domains: false,
        family_dns_enabled,
        profile: policy.profile.clone(),
        account,
    })
}

pub(super) fn day_summary(ctx: &Ctx, account: AccountId, day: DayKey) -> Response {
    let db = lock_db(&ctx.db);
    let summary = match db.day_summary(account, day) {
        Ok(summary) => summary,
        Err(e) => {
            return error_internal(format!("dashboard query failed: {e}"));
        }
    };

    // Which apps are currently blocked, for honest blocked flags.
    let blocked_apps: std::collections::HashSet<i64> = db
        .blocked_subjects(account)
        .ok()
        .into_iter()
        .flatten()
        .filter_map(|(subject, _)| match subject {
            SubjectRef::App(id) => Some(id),
            SubjectRef::Site(_) => None,
        })
        .collect();

    let now = ctx.clock.now_utc();
    let snapshot = db.day_snapshot(account, summary.day).ok();

    // Each enabled budget's use today, exactly as the engine counts it: the
    // weekday-resolved allowance and the seconds of the apps it holds now.
    let limits = db.load_limits().unwrap_or_default();
    let weekday = summary.day.weekday_index().unwrap_or(0);
    let budgets = limits
        .iter()
        .filter(|l| l.enabled)
        .map(|l| st_ipc::BudgetUseDto {
            target: target_to_dto(l.target),
            used_seconds: snapshot.as_ref().map_or(0, |s| s.seconds_used(&l.target)),
            allowed_seconds: l.allowed_secs_for_weekday(weekday),
            timer_expires_utc: snapshot
                .as_ref()
                .and_then(|s| s.active_timer_expires_utc(&l.target))
                .filter(|t| *t > now)
                .map(|t| t.to_rfc3339()),
        })
        .collect();

    Response::DaySummary(st_ipc::DaySummaryDto {
        day: summary.day,
        total_seconds: summary.total_seconds,
        apps: summary
            .apps
            .into_iter()
            .map(|a| UsageRowDto {
                id: a.id,
                label: a.label,
                seconds: a.seconds,
                color: Some(a.category_color),
                blocked: blocked_apps.contains(&a.id),
            })
            .collect(),
        categories: summary
            .categories
            .into_iter()
            .map(|c| UsageRowDto {
                id: c.id,
                label: c.name,
                seconds: c.seconds,
                color: Some(c.color),
                blocked: false,
            })
            .collect(),
        budgets,
        intervals: summary
            .intervals
            .into_iter()
            .map(|i| st_ipc::IntervalDto {
                start_utc: i.start_utc,
                duration_seconds: i.duration_seconds,
                app_id: i.app_id,
            })
            .collect(),
    })
}

/// Seven-day trend plus the previous week's total. The storage layer already
/// guarantees the shape the wire promises (seven zero-filled days, oldest
/// first), so this handler is pure mapping.
pub(super) fn weekly_summary(ctx: &Ctx, account: AccountId, end_day: DayKey) -> Response {
    let db = lock_db(&ctx.db);
    let summary = match db.weekly_summary(account, end_day) {
        Ok(summary) => summary,
        Err(e) => return error_internal(format!("weekly summary query failed: {e}")),
    };

    Response::WeeklySummary(st_ipc::WeeklySummaryDto {
        days: summary
            .days
            .into_iter()
            .map(|d| st_ipc::DailyTotalDto {
                day: d.day,
                total_seconds: d.total_seconds,
            })
            .collect(),
        previous_week_total: summary.previous_week_total,
    })
}

pub(super) fn catalog(ctx: &Ctx, account: AccountId) -> Response {
    let db = lock_db(&ctx.db);
    let now = ctx.clock.now_utc();
    let day = DayKey::from_utc(
        now,
        ctx.clock.local_offset_seconds(),
        read_recover(&ctx.policy, "policy").day_start_minutes,
    );
    let snapshot = db.day_snapshot(account, day).ok();
    let (apps, categories, limits, pending_limits) = match (
        db.list_apps(),
        db.list_categories(),
        db.list_limit_rows(),
        db.list_pending_limits(),
    ) {
        (Ok(apps), Ok(categories), Ok(limits), Ok(pending)) => (apps, categories, limits, pending),
        (Err(e), _, _, _) => return error_internal(format!("list apps: {e}")),
        (_, Err(e), _, _) => return error_internal(format!("list categories: {e}")),
        (_, _, Err(e), _) => return error_internal(format!("list limits: {e}")),
        (_, _, _, Err(e)) => return error_internal(format!("list pending limits: {e}")),
    };

    let sources = db.classification_sources().unwrap_or_default();
    Response::Catalog(st_ipc::CatalogDto {
        apps: apps
            .into_iter()
            .map(|a| st_ipc::AppDto {
                classified_by: sources.get(&a.id).cloned().unwrap_or_else(|| "none".into()),
                publisher: a.publisher,
                id: a.id,
                key: a.key.to_db_string(),
                display_name: a.display_name,
                primary_category: a.primary_category,
                tags: a.tags,
                user_classified: a.user_classified,
            })
            .collect(),
        categories: categories
            .into_iter()
            .map(|c| st_ipc::CategoryDto {
                id: c.id,
                slug: c.slug.clone(),
                name: c.name,
                kind: match c.kind {
                    CategoryKind::Limitable => "limitable",
                    CategoryKind::BlockOnly => "block_only",
                    CategoryKind::NeverBlock => "never_block",
                }
                .to_string(),
                group: st_core::category::Group::of_category(&c.slug)
                    .slug()
                    .to_string(),
                color: c.color,
                builtin: c.builtin,
            })
            .collect(),
        limits: limits
            .iter()
            .filter_map(|l| limit_to_dto(l, snapshot.as_ref(), now))
            .collect(),
        pending_limits: pending_limits
            .iter()
            .filter_map(pending_limit_to_dto)
            .collect(),
    })
}

/// Currently-blocked apps, for the overlay owner. Joins `block_state` with the
/// app rows to hand back a label and key the session helper can match.
pub(super) fn blocked_apps(ctx: &Ctx, account: AccountId) -> Response {
    let db = lock_db(&ctx.db);
    let blocked = match db.blocked_subjects(account) {
        Ok(b) => b,
        Err(e) => return error_internal(format!("list blocks: {e}")),
    };
    let mut out = Vec::new();
    for (subject, _reason) in blocked {
        let SubjectRef::App(app_id) = subject else {
            continue;
        };
        let Some(record) = db.app_record(app_id).ok().flatten() else {
            continue;
        };
        out.push(st_ipc::BlockedAppDto {
            app_id,
            label: record.display_name,
            app_key: record.key.to_db_string(),
        });
    }
    Response::BlockedApps(st_ipc::BlockedAppsDto { blocked: out })
}

pub(super) fn limit_to_dto(
    row: &LimitRow,
    snapshot: Option<&st_storage::DaySnapshot>,
    now: DateTime<Utc>,
) -> Option<st_ipc::LimitDto> {
    let limit = row.to_limit()?;
    let target = target_to_dto(limit.target);
    let timer_expires_utc = snapshot
        .and_then(|s| s.active_timer_expires_utc(&limit.target))
        .filter(|t| *t > now)
        .map(|t| t.to_rfc3339());
    Some(st_ipc::LimitDto {
        id: limit.id,
        target,
        name: row.name.clone(),
        members: st_ipc::BudgetMembersDto {
            categories: limit.members.categories,
            added: limit.members.added,
            left_out: limit.members.left_out,
        },
        default_minutes: limit.default_minutes,
        weekday_minutes: limit.weekday_minutes,
        enabled: limit.enabled,
        timer_expires_utc,
    })
}

pub(super) fn pending_limit_to_dto(
    row: &st_storage::PendingLimitRow,
) -> Option<st_ipc::PendingLimitDto> {
    let target = target_to_dto(row.target?);
    Some(st_ipc::PendingLimitDto {
        id: row.id,
        target,
        action: row.action.clone(),
        default_minutes: row.default_minutes.map(|v| v as u32),
        weekday_minutes: row.weekday_minutes,
        enabled: row.enabled,
        effective_from_utc: row.effective_from_utc.clone(),
    })
}
