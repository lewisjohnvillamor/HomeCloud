-- "Contains" search on file names, from an index.
--
-- Search read every item and its text on every query, because no index
-- could answer "the name contains these letters" and that one condition,
-- OR'd with the rest, ruled out the full-text indexes as well. A trigram
-- index answers it, and search now gathers matches from the indexes first
-- and ranks only those.
--
-- Measured on 200,000 files, 50,000 with text (EXPLAIN ANALYZE,
-- PostgreSQL 16): a word in no file 623 ms -> 0.3 ms, a word in 200
-- documents 628 ms -> 14 ms. A word in every document is no faster, since
-- ranking them all is the work. The index took 8 MB.
--
-- pg_trgm ships with PostgreSQL and is a trusted extension: the owner of
-- the database can create it without being a superuser.
CREATE EXTENSION IF NOT EXISTS pg_trgm;

CREATE INDEX items_name_trigrams ON items USING gin (lower(name) gin_trgm_ops);
