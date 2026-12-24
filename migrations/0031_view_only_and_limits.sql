-- View-only members, and how much each person may store.

ALTER TABLE library_members DROP CONSTRAINT library_members_role_check;
ALTER TABLE library_members
    ADD CONSTRAINT library_members_role_check CHECK (role IN ('owner', 'member', 'viewer')),
    -- NULL is no limit. The owner has none: it is their disk.
    ADD COLUMN storage_limit_bytes bigint CHECK (storage_limit_bytes >= 0),
    ADD CONSTRAINT library_members_owner_unlimited
        CHECK (role <> 'owner' OR storage_limit_bytes IS NULL);

ALTER TABLE invitations DROP CONSTRAINT invitations_role_check;
ALTER TABLE invitations
    ADD CONSTRAINT invitations_role_check CHECK (role IN ('member', 'viewer'));

-- Who last wrote the contents, which is who they count against. NULL for
-- what was there before this, and for files that arrive without HomeCloud.
ALTER TABLE items ADD COLUMN added_by uuid REFERENCES users (id) ON DELETE SET NULL;

-- Query shape: how much one person stores in a library, asked before
-- each upload by someone who has a limit.
CREATE INDEX items_added_by ON items (added_by, library_id) INCLUDE (size_bytes)
    WHERE added_by IS NOT NULL;
CREATE INDEX content_versions_by_person ON content_versions (created_by);
