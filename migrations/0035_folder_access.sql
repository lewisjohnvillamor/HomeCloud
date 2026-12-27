-- People who can see only some folders of a library (ADR 0013).

-- A column of its own, not "has no rows below": someone whose only folder
-- is deleted must be left with nothing, not with everything.
ALTER TABLE library_members
    ADD COLUMN whole_library boolean NOT NULL DEFAULT TRUE,
    ADD CONSTRAINT library_members_owner_sees_all CHECK (role <> 'owner' OR whole_library);
ALTER TABLE invitations ADD COLUMN whole_library boolean NOT NULL DEFAULT TRUE;

-- By id, so access follows a folder that is moved or renamed.
CREATE TABLE member_folders (
    library_id uuid NOT NULL,
    user_id uuid NOT NULL,
    folder_id uuid NOT NULL REFERENCES items (id) ON DELETE CASCADE,
    PRIMARY KEY (library_id, user_id, folder_id),
    FOREIGN KEY (library_id, user_id)
        REFERENCES library_members (library_id, user_id) ON DELETE CASCADE
);
CREATE TABLE invitation_folders (
    invitation_id uuid NOT NULL REFERENCES invitations (id) ON DELETE CASCADE,
    folder_id uuid NOT NULL REFERENCES items (id) ON DELETE CASCADE,
    PRIMARY KEY (invitation_id, folder_id)
);

-- Query shape: what refers to an item that is being deleted.
CREATE INDEX member_folders_by_folder ON member_folders (folder_id);
CREATE INDEX invitation_folders_by_folder ON invitation_folders (folder_id);
