-- Indexes shaped like the queries that page through photos.
--
-- The Photos timeline orders by `COALESCE(taken_at, modified_at) DESC
-- NULLS LAST, lower(name)`. `items_by_capture_date` is `DESC` (which
-- means NULLS FIRST) with no name column, so it did not match, and every
-- page was a sequential scan and a sort of every photo. Places orders the
-- same way over photos with a location.
--
-- Measured on 150,000 photos (EXPLAIN ANALYZE, PostgreSQL 16):
--   timeline, first page   37.6 ms seq scan + sort  ->  0.15 ms index scan
--   places, 500 newest     19.9 ms scan + sort      ->  0.30 ms index scan
--
-- `items_by_capture_date` stays: date-range filters (Ask, "on this day")
-- use it.
CREATE INDEX items_timeline
    ON items (library_id, (COALESCE(taken_at, modified_at)) DESC NULLS LAST, lower(name))
    WHERE trashed_at IS NULL
      AND missing_since IS NULL
      AND (content_type LIKE 'image/%' OR content_type LIKE 'video/%');

CREATE INDEX items_located
    ON items (library_id, (COALESCE(taken_at, modified_at)) DESC NULLS LAST)
    WHERE trashed_at IS NULL
      AND missing_since IS NULL
      AND latitude IS NOT NULL
      AND longitude IS NOT NULL;
