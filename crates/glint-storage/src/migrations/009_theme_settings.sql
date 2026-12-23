-- SDK-005: small settings that a theme keeps for itself. They belong to the
-- package identity (ADR 0006), not to one release, so an update keeps them.
-- `value` is a JSON scalar; the bridge limits its size and the number of keys.
CREATE TABLE theme_settings (
    kind            TEXT NOT NULL,
    package_id      TEXT NOT NULL,
    origin          TEXT NOT NULL,
    key             TEXT NOT NULL CHECK (length(key) BETWEEN 1 AND 64),
    value           TEXT NOT NULL CHECK (length(value) <= 8192),
    PRIMARY KEY (kind, package_id, origin, key)
) STRICT;

-- They go with the last installed release of the package.
CREATE TRIGGER theme_settings_follow_package AFTER DELETE ON packages
WHEN NOT EXISTS (
    SELECT 1 FROM packages
     WHERE kind = OLD.kind AND package_id = OLD.package_id AND origin = OLD.origin
)
BEGIN
    DELETE FROM theme_settings
     WHERE kind = OLD.kind AND package_id = OLD.package_id AND origin = OLD.origin;
END;
