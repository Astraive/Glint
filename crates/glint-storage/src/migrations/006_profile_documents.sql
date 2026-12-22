-- Migration 006 (COR-011): the committed profile documents.
--
-- The exact `profile.json` and `profile.lock` of each activated profile,
-- written in the same transaction as its activation and its install locks.
-- They are the last known-good profile: the files next to each other in the
-- configuration directory are written from them, so a crash between the
-- commit and the file writes, or a damaged file, never loses the profile.
CREATE TABLE profile_documents (
    profile_id      TEXT PRIMARY KEY NOT NULL
                    REFERENCES profiles (profile_id) ON DELETE CASCADE,
    profile_json    TEXT NOT NULL,
    lock_json       TEXT NOT NULL,
    -- 0 from the commit until both files are in place; an open that finds
    -- 0 writes them again.
    files_written   INTEGER NOT NULL CHECK (files_written IN (0, 1)),
    -- The `profile.json` Glint last put in place. A file with any other
    -- content was changed by the user and is never discarded.
    written_json    TEXT
) STRICT;
