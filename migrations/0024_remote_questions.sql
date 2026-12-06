-- Ask your library with the owner's own key (ADR 0008).
--
-- The operator configures a provider; this column is the library owner's
-- separate, explicit yes to sending questions to it. Off by default, and
-- turned off whenever private AI is turned off.
--
-- Nothing a remote model returns is stored, so there is no derived data
-- to delete, and the key lives in the server's configuration, never in
-- this database or its backups.

ALTER TABLE ai_settings
    ADD COLUMN ask_remote boolean NOT NULL DEFAULT false;
