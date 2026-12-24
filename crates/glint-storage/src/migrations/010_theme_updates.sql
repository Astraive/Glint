-- Migration 010 (INS-008): what each update replaced, for going back.
--
-- An update puts a newer release beside the installed one and moves the
-- profiles to it. The replaced release stays in the store, and one row per
-- moved profile says which one it was, because two profiles can come to the
-- newer release from different ones. Where a release came from, down to the Git
-- commit, is on its own row in `packages` (migration 004). Going back deletes
-- the rows, and so does removing either release.
CREATE TABLE theme_updates (
    digest TEXT NOT NULL REFERENCES packages (digest) ON DELETE CASCADE,
    profile_id TEXT NOT NULL REFERENCES profiles (profile_id) ON DELETE CASCADE,
    replaced_digest TEXT NOT NULL REFERENCES packages (digest) ON DELETE CASCADE,
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (digest, profile_id),
    CHECK (digest <> replaced_digest)
) STRICT;
