-- What is directly inside a folder, missing entries included: a scan asks
-- this once per folder, and following a vanished folder down to what was
-- in it asks it per level. `items_by_parent` leaves missing entries out,
-- so it could answer neither.
CREATE INDEX items_in_folder ON items (library_id, parent_id)
    WHERE trashed_at IS NULL;
