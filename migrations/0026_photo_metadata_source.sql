-- Which version of a file a photo's header was read from.
--
-- "Changed since it was read" used to mean `photo_metadata_at <
-- indexed_at`, but every scan stamps `indexed_at` on every row it sees,
-- so every photo looked changed after every scan. Each pass re-read the
-- same 500 and a large library never got its dates, cameras or places.
-- The file's size and modification time at the moment of reading say
-- whether it has really changed. Rows from before this have neither and
-- are read once more.
ALTER TABLE items
    ADD COLUMN photo_metadata_size bigint,
    ADD COLUMN photo_metadata_modified timestamptz;
