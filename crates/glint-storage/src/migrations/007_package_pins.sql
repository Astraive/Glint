-- Migration 007 (INS-009): releases the user asked to keep.
--
-- A pinned release cannot be removed until it is unpinned, also when no
-- profile uses it. The locks that profiles hold are `install_locks`.

ALTER TABLE packages ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0 CHECK (pinned IN (0, 1));
