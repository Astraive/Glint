-- Migration 010 (INS-008): what each update replaced, for going back.
--
-- An update puts a newer release beside the installed one and moves the
-- profiles to it. The replaced release stays in the store, and this row says
-- which one it was. Where a release came from, down to the Git commit, is on
-- its own row in `packages` (migration 004). Going back deletes the row, and so
-- does removing either release.
CREATE TABLE theme_updates (
    digest TEXT PRIMARY KEY NOT NULL REFERENCES packages (digest) ON DELETE CASCADE,
    replaced_digest TEXT NOT NULL REFERENCES packages (digest) ON DELETE CASCADE,
    updated_at INTEGER NOT NULL,
    CHECK (digest <> replaced_digest)
) STRICT;
