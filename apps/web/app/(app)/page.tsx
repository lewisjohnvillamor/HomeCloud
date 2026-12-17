"use client";

import { useEffect, useState } from "react";
import { useActiveLibrary } from "@/components/session/session-provider";
import { MemoriesSection } from "@/components/memories/memories-section";
import { EmptyState } from "@/components/ui/states";
import { browse, fetchPhotos, PHOTO_PAGE_SIZE } from "@/lib/api/endpoints";
import styles from "./home.module.css";

type Counts = {
  items: number | null;
  photos: number | null;
  videos: number | null;
  /** The timeline is longer than the one page read to count it. */
  more: boolean;
};

export default function HomePage() {
  const library = useActiveLibrary();
  const [counts, setCounts] = useState<Counts>({
    items: null,
    photos: null,
    videos: null,
    more: false,
  });

  const libraryId = library?.id ?? null;

  useEffect(() => {
    if (!libraryId) {
      return;
    }

    const controller = new AbortController();

    void Promise.all([
      browse(libraryId, "", { signal: controller.signal }),
      fetchPhotos(libraryId, { limit: PHOTO_PAGE_SIZE }, { signal: controller.signal }),
    ]).then(([listing, photos]) => {
      if (controller.signal.aborted) {
        return;
      }

      setCounts({
        items: listing.ok ? listing.data.items.length : null,
        photos: photos.ok ? photos.data.filter((item) => !item.isVideo).length : null,
        videos: photos.ok ? photos.data.filter((item) => item.isVideo).length : null,
        more: photos.ok && photos.data.length >= PHOTO_PAGE_SIZE,
      });
    });

    return () => controller.abort();
  }, [libraryId]);

  return (
    <>
      {library ? (
        <>
          <h1>{library.name}</h1>
          <p className={styles.lead}>{summary(counts)}</p>

          <section aria-labelledby="memories-heading">
            <h2 id="memories-heading" className={styles.visuallyHidden}>
              Memories
            </h2>
            <MemoriesSection library={library.id} />
          </section>
        </>
      ) : (
        <>
          <h1>HomeCloud</h1>
          <EmptyState
            title="No library yet"
            description="This account is not a member of any library. Ask the person who runs this server to add you to one."
          />
        </>
      )}
    </>
  );
}

function plural(count: number, one: string, many: string) {
  return `${count} ${count === 1 ? one : many}`;
}

/** One plain sentence about what is here and where it lives. */
function summary({ items, photos, videos, more }: Counts) {
  // Counted from one page of the timeline. Past that, the true thing to
  // say is that there are more than a page's worth, not a wrong number.
  const media = more
    ? [`More than ${PHOTO_PAGE_SIZE} photos and videos`]
    : [
        photos === null ? null : plural(photos, "photo", "photos"),
        videos ? plural(videos, "video", "videos") : null,
      ];
  const parts = [
    ...media,
    items === null ? null : `${plural(items, "item", "items")} at the top level`,
  ].filter(Boolean);

  const where = "Kept on this server; nothing here is uploaded anywhere else.";
  if (parts.length === 0) {
    return where;
  }
  const list =
    parts.length === 1 ? parts[0] : `${parts.slice(0, -1).join(", ")} and ${parts.at(-1)}`;
  return `${list}. ${where}`;
}
