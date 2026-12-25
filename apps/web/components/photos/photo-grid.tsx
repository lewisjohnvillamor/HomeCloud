"use client";

import { useCallback, useEffect, useMemo, useRef, useState, type CSSProperties } from "react";
import { Button } from "@/components/ui/button";
import { fetchPhotos, PHOTO_PAGE_SIZE } from "@/lib/api/endpoints";
import type { Item } from "@/lib/api/types";
import { useAsyncData } from "@/lib/hooks/use-async-data";
import { EmptyState, ErrorState, PendingState } from "@/components/ui/states";
import { Viewer } from "@/components/viewer/viewer";
import { film, shapeOf } from "@/components/film/film";
import { PhotoTile } from "./photo-tile";
import styles from "./photo-grid.module.css";

/**
 * Says what is actually here rather than calling everything a photo: a
 * timeline of eleven pictures and one clip is not "12 photos".
 */
function describe(items: Item[]): string {
  const videos = items.filter((item) => item.isVideo).length;
  const photos = items.length - videos;

  const parts: string[] = [];
  if (photos > 0) {
    parts.push(`${photos} photo${photos === 1 ? "" : "s"}`);
  }
  if (videos > 0) {
    parts.push(`${videos} video${videos === 1 ? "" : "s"}`);
  }

  return parts.join(" · ");
}

const NO_ITEMS: Item[] = [];

/** A month this small shares its line with its neighbours. */
const SMALL_MONTH = 3;

/** Photos grouped under the month they were taken. */
type Month = { key: string; label: string; photos: Item[] };

/**
 * Groups by month, newest first, with anything undated collected at the
 * end rather than guessed at. This is what makes a photo library read as
 * a timeline instead of an undifferentiated wall.
 *
 * The camera's date wins over the file's: copying a folder of holiday
 * photos to a new disk rewrites every file time, and a timeline that
 * puts a decade of pictures under this month is no timeline at all.
 */
function groupByMonth(photos: Item[]): Month[] {
  const months = new Map<string, Month>();

  for (const photo of photos) {
    const taken = photo.takenAt ?? photo.modifiedAt;
    const date = taken ? new Date(taken) : null;
    const valid = date && !Number.isNaN(date.getTime());

    // The camera's own date, or the file's in this person's time.
    const utc = photo.takenAt !== null;
    const year = utc ? date?.getUTCFullYear() : date?.getFullYear();
    const at = (utc ? date?.getUTCMonth() : date?.getMonth()) ?? 0;
    const key = valid ? `${year}-${String(at + 1).padStart(2, "0")}` : "undated";
    const label = valid
      ? date.toLocaleDateString(undefined, {
          month: "long",
          year: "numeric",
          timeZone: utc ? "UTC" : undefined,
        })
      : "No date";

    const month = months.get(key) ?? { key, label, photos: [] };
    month.photos.push(photo);
    months.set(key, month);
  }

  return [...months.values()].sort((a, b) => {
    if (a.key === "undated") return 1;
    if (b.key === "undated") return -1;

    return b.key.localeCompare(a.key);
  });
}

/**
 * The photo timeline, including videos.
 *
 * Tiles are generated thumbnails — a poster frame for a video — never
 * originals: a library of a few thousand items has to load on a phone
 * over a home network.
 */
export function PhotoGrid({
  library,
  selecting,
  selected,
  favorites,
  onToggleSelected,
  onToggleFavorite,
}: {
  library: string;
  selecting?: boolean;
  selected?: ReadonlySet<string>;
  favorites?: ReadonlySet<string>;
  onToggleSelected?: (photo: Item) => void;
  onToggleFavorite?: (photo: Item) => void;
}) {
  const load = useCallback(
    (signal: AbortSignal) => fetchPhotos(library, { limit: PHOTO_PAGE_SIZE }, { signal }),
    [library],
  );
  const { state, reload } = useAsyncData<Item[]>(load);
  const firstPage = useMemo(() => (state.phase === "ready" ? state.data : NO_ITEMS), [state]);

  // Later pages, kept against the first page they follow: a reload or a
  // different library starts again from the newest, with no effect to
  // reset them. The server pages the timeline; asking once showed the
  // newest page and nothing older.
  const [later, setLater] = useState<{ after: Item[]; items: Item[]; done: boolean }>({
    after: NO_ITEMS,
    items: NO_ITEMS,
    done: false,
  });
  const ownPages = later.after === firstPage;
  const laterItems = useMemo(() => (ownPages ? later.items : NO_ITEMS), [ownPages, later.items]);
  const photos = useMemo(() => [...firstPage, ...laterItems], [firstPage, laterItems]);
  const months = useMemo(() => groupByMonth(photos), [photos]);
  const inOrder = useMemo(() => months.flatMap((month) => month.photos), [months]);
  const numbers = useMemo(
    () => new Map(inOrder.map((photo, index) => [photo.id, index + 1])),
    [inOrder],
  );
  const [viewing, setViewing] = useState<string | null>(null);

  const lastPageFull = ownPages ? !later.done : firstPage.length === PHOTO_PAGE_SIZE;
  const [loadingMore, setLoadingMore] = useState(false);
  const [moreFailed, setMoreFailed] = useState<string | null>(null);

  const loadMore = useCallback(async () => {
    if (loadingMore || !lastPageFull) return;
    setLoadingMore(true);
    setMoreFailed(null);
    const result = await fetchPhotos(library, {
      limit: PHOTO_PAGE_SIZE,
      offset: firstPage.length + laterItems.length,
    });
    setLoadingMore(false);
    if (!result.ok) {
      setMoreFailed(result.problem.detail);
      return;
    }
    setLater({
      after: firstPage,
      items: [...laterItems, ...result.data],
      done: result.data.length < PHOTO_PAGE_SIZE,
    });
  }, [library, firstPage, laterItems, lastPageFull, loadingMore]);

  // Read from here by the observer, which would otherwise be made again
  // for every change of `loadMore`, and report at once that the end is in
  // sight: after a failure that asked again without a pause.
  const nearEnd = useRef<() => void>(() => {});
  useEffect(() => {
    nearEnd.current = () => {
      if (moreFailed === null) void loadMore();
    };
  }, [loadMore, moreFailed]);

  // The next page is asked for as the end of the grid comes near, so
  // scrolling simply carries on. The button does the same from a
  // keyboard, or where there is no observer.
  const sentinel = useRef<HTMLDivElement | null>(null);
  useEffect(() => {
    const target = sentinel.current;
    if (!target || !lastPageFull || typeof IntersectionObserver === "undefined") return;
    const observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((entry) => entry.isIntersecting)) nearEnd.current();
      },
      { rootMargin: "800px 0px" },
    );
    observer.observe(target);
    return () => observer.disconnect();
    // `photos.length`: a page too short to push the end out of sight
    // changes nothing the observer would report.
  }, [lastPageFull, photos.length]);

  if (state.phase === "loading") {
    return <PendingState label="Loading photos…" />;
  }

  if (state.phase === "failed") {
    return (
      <ErrorState
        title="Photos could not be loaded"
        description={state.problem.detail}
        actionLabel="Try again"
        onAction={() => void reload({ showPending: true })}
      />
    );
  }

  if (photos.length === 0) {
    return (
      <EmptyState
        title="No photos yet"
        description="Photos and videos you add to Files appear here by themselves, in the order they were taken."
      />
    );
  }

  return (
    <>
      <p className={styles.note}>
        {describe(photos)}
        {lastPageFull ? " so far" : ""}
      </p>

      <div className={styles.months}>
        {months.map((month) => (
          <section
            key={month.key}
            className={styles.month}
            aria-labelledby={`month-${month.key}`}
            data-small={month.photos.length <= SMALL_MONTH ? "true" : undefined}
            style={
              {
                "--frames": month.photos.length,
                "--shapes": month.photos
                  .reduce((sum, photo) => sum + shapeOf(photo), 0)
                  .toFixed(4),
              } as CSSProperties
            }
          >
            <h2 id={`month-${month.key}`} className={styles.monthHeading}>
              {month.label}
              <span className={styles.monthCount}>{month.photos.length}</span>
            </h2>

            <ul className={film.strip}>
              {month.photos.map((photo) => (
                <PhotoTile
                  key={photo.id}
                  photo={photo}
                  number={numbers.get(photo.id) ?? 0}
                  selecting={selecting}
                  selected={selected?.has(photo.id)}
                  favorite={favorites?.has(photo.id)}
                  onToggleSelected={onToggleSelected}
                  onToggleFavorite={onToggleFavorite}
                  onOpen={(opened) => setViewing(opened.id)}
                />
              ))}
            </ul>
          </section>
        ))}
      </div>

      {viewing ? (
        <Viewer
          items={inOrder}
          open={viewing}
          onOpen={setViewing}
          onClose={() => setViewing(null)}
          favorites={favorites}
          onToggleFavorite={onToggleFavorite}
        />
      ) : null}

      {lastPageFull ? (
        <div ref={sentinel} className={styles.more}>
          {moreFailed ? <p className={styles.note}>{moreFailed}</p> : null}
          <Button onClick={() => void loadMore()} disabled={loadingMore}>
            {loadingMore ? "Loading more…" : moreFailed ? "Try again" : "Show more photos"}
          </Button>
        </div>
      ) : null}
    </>
  );
}
