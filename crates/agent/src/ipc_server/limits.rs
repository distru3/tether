//! Limits and overrides, including the anti-impulse cooldown, and budgets
//! as groups of apps (docs/adr/0008-budgets-as-app-groups.md).

use st_core::limits::Members;
use st_ipc::BudgetMembersDto;

use super::*;

/// A limit edit as sent by the UI, grouped so the handler stays readable.
#[derive(Debug, Clone)]
pub(super) struct LimitSpec {
    pub(super) target: LimitTargetDto,
    pub(super) default_minutes: u32,
    pub(super) weekday_minutes: [Option<u32>; 7],
    pub(super) enabled: bool,
}

pub(super) fn set_limit(ctx: &Ctx, spec: LimitSpec, now: DateTime<Utc>) -> Response {
    let db = lock_db(&ctx.db);
    let Some(target) = dto_to_target(&spec.target) else {
        return bad_request("unknown limit target".into());
    };
    if let Err(code) = validate_target(&db, &target) {
        return Response::Error {
            code,
            message: "target cannot carry a time limit".into(),
        };
    }

    // A failed read must never masquerade as "no existing limit": that would
    // route a loosening edit down the apply-immediately path and defeat the
    // anti-impulse cooldown precisely when the database is misbehaving.
    let existing = match db.load_limits() {
        Ok(limits) => limits.into_iter().find(|l| l.target == target),
        Err(e) => return error_internal(format!("load limits: {e}")),
    };
    let effective = match existing {
        // Tightening, a brand-new limit, and switching a limit OFF apply
        // immediately. Disabling is deliberately an *instant* escape hatch:
        // the anti-impulse cooldown exists to stop future-you from granting
        // itself more minutes, not from standing an order down entirely.
        Some(existing)
            if !spec.enabled
                || !is_loosening(&existing, spec.default_minutes, spec.weekday_minutes) =>
        {
            now
        }
        // Only loosening *minutes* while staying enabled waits out the
        // cooldown, and only where it is the safeguard (docs/adr/0006).
        Some(_) => match cooldown_hours(ctx, &db) {
            Ok(hours) => now + Duration::hours(hours),
            Err(e) => return error_internal(format!("read pin: {e}")),
        },
        None => now,
    };

    let result = if effective > now {
        db.queue_pending_update(
            &target,
            spec.default_minutes,
            spec.weekday_minutes,
            spec.enabled,
            effective,
        )
    } else {
        db.upsert_limit(
            &st_core::limits::Limit {
                id: 0,
                target,
                // The group keeps its members; `upsert_limit` writes minutes.
                members: Members::default(),
                default_minutes: spec.default_minutes,
                weekday_minutes: spec.weekday_minutes,
                enabled: spec.enabled,
            },
            now,
        )
    };
    match result {
        Ok(()) => Response::Accepted {
            hud: None,
            effective_utc: effective.to_rfc3339(),
        },
        Err(e) => error_internal(format!("set limit: {e}")),
    }
}

/// How long a loosened limit waits. For a guardian with a PIN the PIN is the
/// safeguard: `auth` already demanded it, so the change applies at once. For
/// "Me" (or a guardian who has not set a PIN yet) the wait stops impulses.
fn cooldown_hours(ctx: &Ctx, db: &Db) -> st_storage::Result<i64> {
    let policy = read_recover(&ctx.policy, "policy");
    if policy.profile == "guardian" && db.pin_hash()?.is_some() {
        return Ok(0);
    }
    Ok(policy.limit_cooldown_hours.max(0))
}

pub(super) fn delete_limit(ctx: &Ctx, target: LimitTargetDto, now: DateTime<Utc>) -> Response {
    let db = lock_db(&ctx.db);
    let Some(target) = dto_to_target(&target) else {
        return bad_request("unknown limit target".into());
    };
    // Deleting lifts enforcement instantly (owner decision, 2026-08): the
    // cooldown protects against loosening minutes on impulse, not against
    // switching a limit off. The enforcer's next evaluation tick lifts any
    // block the deleted limit caused.
    match db.delete_limit_by_target(&target) {
        Ok(()) => Response::Accepted {
            hud: None,
            effective_utc: now.to_rfc3339(),
        },
        Err(e) => error_internal(format!("delete limit: {e}")),
    }
}

pub(super) fn cancel_pending_limit(ctx: &Ctx, target: LimitTargetDto) -> Response {
    let db = lock_db(&ctx.db);
    let Some(target) = dto_to_target(&target) else {
        return bad_request("unknown limit target".into());
    };
    match db.cancel_pending_limit(&target) {
        Ok(()) => {
            // we just use the current time from clock
            Response::Accepted {
                hud: None,
                effective_utc: ctx.clock.now_utc().to_rfc3339(),
            }
        }
        Err(e) => error_internal(format!("cancel pending limit: {e}")),
    }
}

pub(super) fn grant_override(
    ctx: &Ctx,
    account: AccountId,
    target: LimitTargetDto,
    seconds: i64,
    now: DateTime<Utc>,
) -> Response {
    // Strict mode and the PIN are checked by `auth` before dispatch.
    let db = lock_db(&ctx.db);
    let Some(target) = dto_to_target(&target) else {
        return bad_request("unknown limit target".into());
    };
    let seconds = seconds.clamp(1, 24 * 3600);
    // Attribute the bonus to the user's local day — the same computation the
    // sampler/enforcer use — not to the UTC calendar day. Hard-coding offset
    // zero put evening overrides west of UTC onto tomorrow's budget.
    let day = DayKey::from_utc(
        now,
        ctx.clock.local_offset_seconds(),
        read_recover(&ctx.policy, "policy").day_start_minutes,
    );
    match db.grant_override(account, &target, day, seconds, now, Some("user override")) {
        Ok(()) => accepted(now),
        Err(e) => error_internal(format!("grant override: {e}")),
    }
}

/// A limit is "loosening" if any time dimension went up. Disabling is NOT
/// counted here: it is handled one branch above as an instant action, by
/// design (the cooldown guards minute-loosening, not standing a order down).
pub(super) fn is_loosening(
    existing: &st_core::limits::Limit,
    default_minutes: u32,
    weekday_minutes: [Option<u32>; 7],
) -> bool {
    if default_minutes > existing.default_minutes {
        return true;
    }
    weekday_minutes
        .iter()
        .zip(existing.weekday_minutes.iter())
        .any(|(new, old)| {
            let new_effective = new.unwrap_or(default_minutes);
            let old_effective = old.unwrap_or(existing.default_minutes);
            new_effective > old_effective
        })
}

pub(super) fn validate_target(db: &Db, target: &LimitTarget) -> Result<(), ErrorCode> {
    match target {
        LimitTarget::Total => Ok(()),
        LimitTarget::Group(id) => match db.group_exists(*id) {
            Ok(true) => Ok(()),
            Ok(false) => Err(ErrorCode::NotFound),
            Err(_) => Err(ErrorCode::Internal),
        },
    }
}

/// A budget's members, checked: it must hold something, and every category
/// it follows must be one a time budget can apply to.
fn validate_members(db: &Db, dto: &BudgetMembersDto) -> Result<Members, Box<Response>> {
    if dto.categories.is_empty() && dto.added.is_empty() {
        return Err(Box::new(bad_request(
            "a budget needs at least one group or app".into(),
        )));
    }
    for category in &dto.categories {
        match db.category_kind(*category) {
            Ok(Some(CategoryKind::Limitable)) => {}
            Ok(_) => {
                return Err(Box::new(Response::Error {
                    code: ErrorCode::NotLimitable,
                    message: format!("category {category} cannot carry a time limit"),
                }))
            }
            Err(e) => return Err(Box::new(error_internal(format!("read category: {e}")))),
        }
    }
    Ok(Members {
        categories: dto.categories.clone(),
        added: dto.added.clone(),
        left_out: dto.left_out.clone(),
    })
}

/// A budget spec as sent by the UI's editor.
#[derive(Debug, Clone)]
pub(super) struct BudgetSpec {
    pub(super) name: Option<String>,
    pub(super) members: BudgetMembersDto,
    pub(super) default_minutes: u32,
    pub(super) weekday_minutes: [Option<u32>; 7],
}

/// A new budget: its group and its limit, at once (adding only tightens).
pub(super) fn create_budget(ctx: &Ctx, spec: BudgetSpec, now: DateTime<Utc>) -> Response {
    let mut db = lock_db(&ctx.db);
    let members = match validate_members(&db, &spec.members) {
        Ok(m) => m,
        Err(response) => return *response,
    };
    let group = match db.create_group(spec.name.as_deref(), &members, now) {
        Ok(id) => id,
        Err(e) => return error_internal(format!("create budget: {e}")),
    };
    let limit = st_core::limits::Limit {
        weekday_minutes: spec.weekday_minutes,
        ..st_core::limits::Limit::group(0, group, members, spec.default_minutes)
    };
    if let Err(e) = db.upsert_limit(&limit, now) {
        let _ = db.delete_unused_groups();
        return error_internal(format!("create budget: {e}"));
    }
    accepted(now)
}

/// Change which apps a budget holds and its name. Applies at once; `auth`
/// has already asked for the PIN (docs/adr/0008).
pub(super) fn set_budget_apps(
    ctx: &Ctx,
    group: i64,
    name: Option<String>,
    members: BudgetMembersDto,
    now: DateTime<Utc>,
) -> Response {
    let mut db = lock_db(&ctx.db);
    let members = match validate_members(&db, &members) {
        Ok(m) => m,
        Err(response) => return *response,
    };
    match db.set_group(group, name.as_deref(), &members) {
        Ok(()) => accepted(now),
        Err(st_storage::StorageError::GroupNotFound(_)) => Response::Error {
            code: ErrorCode::NotFound,
            message: format!("budget group {group} not found"),
        },
        Err(e) => error_internal(format!("set budget apps: {e}")),
    }
}

/// "+15 minutes" for one app: extra time on every budget that has run out
/// for it, so it actually opens; if none has (it is not blocked by a
/// budget), on the tightest one that holds it.
pub(super) fn extend_app(
    ctx: &Ctx,
    account: AccountId,
    app: i64,
    seconds: i64,
    now: DateTime<Utc>,
) -> Response {
    let targets = {
        let db = lock_db(&ctx.db);
        let day = DayKey::from_utc(
            now,
            ctx.clock.local_offset_seconds(),
            read_recover(&ctx.policy, "policy").day_start_minutes,
        );
        let record = match db.app_record(app) {
            Ok(Some(r)) => r,
            Ok(None) => {
                return Response::Error {
                    code: ErrorCode::NotFound,
                    message: format!("app {app} not found"),
                }
            }
            Err(e) => return error_internal(format!("read app: {e}")),
        };
        let limits = match db.load_limits() {
            Ok(l) => l,
            Err(e) => return error_internal(format!("load limits: {e}")),
        };
        let snapshot = match db.day_snapshot(account, day) {
            Ok(s) => s,
            Err(e) => return error_internal(format!("read usage: {e}")),
        };
        let engine = st_core::limits::LimitEngine::with_default_warnings(limits);
        let budgets = engine.budgets_for(
            app,
            &record.all_categories(),
            day.weekday_index().unwrap_or(0),
            &snapshot,
        );
        let spent: Vec<LimitTarget> = budgets
            .iter()
            .filter(|b| b.exhausted())
            .map(|b| b.target)
            .collect();
        if spent.is_empty() {
            budgets.first().map(|b| b.target).into_iter().collect()
        } else {
            spent
        }
    };
    if targets.is_empty() {
        return Response::Error {
            code: ErrorCode::NotFound,
            message: "no budget limits this app".into(),
        };
    }
    for target in targets {
        let dto = target_to_dto(target);
        if let Response::Error { code, message } = grant_override(ctx, account, dto, seconds, now) {
            return Response::Error { code, message };
        }
    }
    accepted(now)
}

pub(super) fn dto_to_target(dto: &LimitTargetDto) -> Option<LimitTarget> {
    match dto {
        LimitTargetDto::Group { id } => Some(LimitTarget::Group(*id)),
        LimitTargetDto::Total => Some(LimitTarget::Total),
    }
}

pub(super) fn target_to_dto(target: LimitTarget) -> LimitTargetDto {
    match target {
        LimitTarget::Group(id) => LimitTargetDto::Group { id },
        LimitTarget::Total => LimitTargetDto::Total,
    }
}
