-- How each app got its category, and with which app list
-- (docs/adr/0007-app-categorization.md).
--
-- `classified_by`: 'user' (a person chose it; never changed by the agent),
-- 'signature', 'path', 'publisher', 'keyword' (which classifier rule), or
-- 'none' (nothing matched). `classifier_version` is the app list's version
-- when the classifier last looked; NULL means "never", so every app not
-- sorted by a person is sorted again with the current list on next start.

ALTER TABLE apps ADD COLUMN classified_by TEXT NOT NULL DEFAULT 'none';
ALTER TABLE apps ADD COLUMN classifier_version TEXT;
UPDATE apps SET classified_by = 'user' WHERE user_classified = 1;
