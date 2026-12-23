-- Migration 008 (CLI-004): the theme that was active before this one, for
-- `glint theme revert`. One row, written with every activation that changes
-- the active profile or its base release. No foreign keys: the release or the
-- profile may be removed later, and reverting says so then.

CREATE TABLE previous_theme (
    singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
    profile_id TEXT NOT NULL,
    base_digest TEXT NOT NULL
) STRICT;
