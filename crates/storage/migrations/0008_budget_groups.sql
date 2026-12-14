-- Budgets are groups of apps (docs/adr/0008-budgets-as-app-groups.md).
--
-- A group's apps: every app in a category it follows, plus apps added by
-- hand (included = 1), minus apps left out (included = 0). A NULL name
-- means the UI names it from what it holds.

CREATE TABLE app_groups (
  id          INTEGER PRIMARY KEY,
  name        TEXT,
  created_utc TEXT NOT NULL
);

CREATE TABLE group_categories (
  group_id    INTEGER NOT NULL REFERENCES app_groups(id) ON DELETE CASCADE,
  category_id INTEGER NOT NULL REFERENCES categories(id) ON DELETE CASCADE,
  PRIMARY KEY (group_id, category_id)
) WITHOUT ROWID;

CREATE TABLE group_apps (
  group_id INTEGER NOT NULL REFERENCES app_groups(id) ON DELETE CASCADE,
  app_id   INTEGER NOT NULL REFERENCES apps(id) ON DELETE CASCADE,
  included INTEGER NOT NULL CHECK (included IN (0, 1)),
  PRIMARY KEY (group_id, app_id)
) WITHOUT ROWID;

-- Every app or category limit becomes a group that limits the same apps,
-- numbered after the limit so pending changes and extra time can follow.
INSERT INTO app_groups (id, name, created_utc)
  SELECT id, NULL, created_utc FROM limits WHERE target_type IN ('app', 'category');
INSERT INTO group_categories (group_id, category_id)
  SELECT id, target_id FROM limits WHERE target_type = 'category';
INSERT INTO group_apps (group_id, app_id, included)
  SELECT id, target_id, 1 FROM limits WHERE target_type = 'app';

-- The target kinds narrow to 'group' and 'total', so the three tables that
-- name a target are rebuilt with the new CHECK.

CREATE TABLE limits_new (
  id                 INTEGER PRIMARY KEY,
  target_type        TEXT    NOT NULL CHECK (target_type IN ('group', 'total')),
  -- The group's id; NULL when target_type = 'total'.
  target_id          INTEGER,
  default_minutes    INTEGER NOT NULL CHECK (default_minutes >= 0),
  weekday_minutes    TEXT    NOT NULL DEFAULT '[null,null,null,null,null,null,null]',
  enabled            INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1)),
  created_utc        TEXT    NOT NULL,
  effective_from_utc TEXT
);
INSERT INTO limits_new
    (id, target_type, target_id, default_minutes, weekday_minutes, enabled,
     created_utc, effective_from_utc)
  SELECT id,
         CASE target_type WHEN 'total' THEN 'total' ELSE 'group' END,
         CASE target_type WHEN 'total' THEN NULL ELSE id END,
         default_minutes, weekday_minutes, enabled, created_utc, effective_from_utc
  FROM limits;

CREATE TABLE pending_limits_new (
  id                 INTEGER PRIMARY KEY,
  target_type        TEXT    NOT NULL CHECK (target_type IN ('group', 'total')),
  target_id          INTEGER,
  action             TEXT    NOT NULL CHECK (action IN ('update', 'delete')),
  default_minutes    INTEGER,
  weekday_minutes    TEXT,
  enabled            INTEGER,
  effective_from_utc TEXT    NOT NULL
);
-- A queued change follows its limit to the limit's new group; one for a
-- target with no limit has nothing to change and is dropped.
INSERT INTO pending_limits_new
    (id, target_type, target_id, action, default_minutes, weekday_minutes,
     enabled, effective_from_utc)
  SELECT p.id,
         CASE p.target_type WHEN 'total' THEN 'total' ELSE 'group' END,
         CASE p.target_type WHEN 'total' THEN NULL ELSE l.id END,
         p.action, p.default_minutes, p.weekday_minutes, p.enabled, p.effective_from_utc
  FROM pending_limits p
  LEFT JOIN limits l ON l.target_type = p.target_type AND l.target_id = p.target_id
  WHERE p.target_type = 'total' OR l.id IS NOT NULL;

CREATE TABLE overrides_new (
  id           INTEGER PRIMARY KEY,
  account_id   INTEGER NOT NULL DEFAULT 0,
  target_type  TEXT    NOT NULL CHECK (target_type IN ('group', 'total')),
  target_id    INTEGER,
  day_key      INTEGER NOT NULL,
  granted_secs INTEGER NOT NULL CHECK (granted_secs > 0),
  granted_utc  TEXT    NOT NULL,
  reason       TEXT,
  expires_utc  TEXT
);
INSERT INTO overrides_new
    (id, account_id, target_type, target_id, day_key, granted_secs, granted_utc,
     reason, expires_utc)
  SELECT o.id, o.account_id,
         CASE o.target_type WHEN 'total' THEN 'total' ELSE 'group' END,
         CASE o.target_type WHEN 'total' THEN NULL ELSE l.id END,
         o.day_key, o.granted_secs, o.granted_utc, o.reason, o.expires_utc
  FROM overrides o
  LEFT JOIN limits l ON l.target_type = o.target_type AND l.target_id = o.target_id
  WHERE o.target_type = 'total' OR l.id IS NOT NULL;

DROP TABLE limits;
ALTER TABLE limits_new RENAME TO limits;
CREATE UNIQUE INDEX limits_target_unique
    ON limits (target_type, IFNULL(target_id, -1));

DROP TABLE pending_limits;
ALTER TABLE pending_limits_new RENAME TO pending_limits;
CREATE UNIQUE INDEX pending_limits_target_unique
    ON pending_limits (target_type, IFNULL(target_id, -1));

DROP TABLE overrides;
ALTER TABLE overrides_new RENAME TO overrides;
CREATE INDEX idx_overrides_day ON overrides (day_key);
