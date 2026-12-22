-- CAP-004: only new explicit profile/release approvals are authoritative.
-- Migration 001's digest-only rows have no profile; do not copy or infer one.
CREATE UNIQUE INDEX packages_grant_identity
ON packages (digest, kind, package_id, origin, version);

CREATE TABLE profile_grants (
    profile_id TEXT NOT NULL REFERENCES profiles (profile_id) ON DELETE CASCADE,
    digest TEXT NOT NULL,
    kind TEXT NOT NULL,
    package_id TEXT NOT NULL,
    origin TEXT NOT NULL,
    version TEXT NOT NULL,
    capability TEXT NOT NULL,
    PRIMARY KEY (profile_id, digest, capability),
    FOREIGN KEY (digest, kind, package_id, origin, version)
        REFERENCES packages (digest, kind, package_id, origin, version) ON DELETE CASCADE
) STRICT;

CREATE INDEX profile_grants_by_digest ON profile_grants (digest);
