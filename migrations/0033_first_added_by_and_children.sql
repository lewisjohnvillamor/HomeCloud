-- Whose a file was to begin with. `added_by` is whoever wrote the contents
-- it has now, for storage limits, and moves when someone else saves over
-- it. Deciding by that who may delete a file forever let any member take
-- over the owner's file by saving it, and then destroy it and its history.
--
-- NULL is "not known", which leaves deleting it forever to the owner. That
-- includes every file that has been replaced before now: nothing recorded
-- who added it.
ALTER TABLE items ADD COLUMN first_added_by uuid REFERENCES users (id) ON DELETE SET NULL;
UPDATE items SET first_added_by = added_by
 WHERE added_by IS NOT NULL
   AND NOT EXISTS (SELECT 1 FROM content_versions v WHERE v.item_id = items.id);
CREATE INDEX items_first_added_by ON items (first_added_by) WHERE first_added_by IS NOT NULL;

-- Query shape: what is in a folder, live or trashed, by the folder alone;
-- also what PostgreSQL asks for every row deleted, because parent_id refers
-- to items. The other indexes on parent_id leave some rows out, so it read
-- the whole table each time.
CREATE INDEX items_children ON items (parent_id) WHERE parent_id IS NOT NULL;
