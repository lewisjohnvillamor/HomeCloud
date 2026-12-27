"use client";

import Link from "next/link";
import { useEffect, useState } from "react";
import { BackupNotice } from "@/components/backup/backup-notice";
import { useActiveLibrary, useCanChange, useServerOwner } from "@/components/session/session-provider";
import { MemoriesSection } from "@/components/memories/memories-section";
import { buttonStyles } from "@/components/ui/button";
import { Icon } from "@/components/ui/icon";
import { PageHeader } from "@/components/ui/page-header";
import { EmptyState } from "@/components/ui/states";
import { Hidden } from "@/components/ui/visually-hidden";
import { browse, fetchPhotos, fetchSharesForLibrary, PHOTO_PAGE_SIZE } from "@/lib/api/endpoints";
import type { Item, Share } from "@/lib/api/types";
import { formatDate } from "@/lib/format";
import styles from "./home.module.css";

type Glance = {
  /** The folders at the top of the library. */
  folders: Item[];
  /** Links that work right now: worth seeing without going to look. */
  shares: Share[];
  photos: number | null;
  videos: number | null;
  /** The timeline is longer than the one page read to count it. */
  more: boolean;
};

/** A way in, not a second file list. */
const FOLDERS_SHOWN = 12;
const SHARES_SHOWN = 5;

export default function HomePage() {
  const library = useActiveLibrary();
  const canChange = useCanChange();
  const serverOwner = useServerOwner();
  const [glance, setGlance] = useState<Glance>({
    folders: [],
    shares: [],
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
      fetchSharesForLibrary(libraryId, { signal: controller.signal }),
    ]).then(([listing, photos, shares]) => {
      if (controller.signal.aborted) {
        return;
      }

      setGlance({
        folders: listing.ok ? listing.data.items.filter((item) => item.kind === "folder") : [],
        shares: shares.ok ? shares.data : [],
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
          <PageHeader title={library.name} lead={summary(glance)}>
            {canChange ? (
              <Link className={buttonStyles.button} href="/files">
                <Icon name="upload" />
                Add files
              </Link>
            ) : null}
          </PageHeader>

          {serverOwner ? <BackupNotice /> : null}

          <section aria-labelledby="memories-heading">
            <h2 id="memories-heading">
              <Hidden>Memories</Hidden>
            </h2>
            <MemoriesSection library={library.id} />
          </section>

          {glance.folders.length > 0 || glance.shares.length > 0 ? (
            <div className={styles.lists}>
              {glance.folders.length > 0 ? (
                <section aria-labelledby="folders-heading">
                  <h2 id="folders-heading" className={styles.heading}>
                    Folders
                  </h2>
                  <ul className={`${styles.list} ${styles.folders}`}>
                    {glance.folders.slice(0, FOLDERS_SHOWN).map((folder) => (
                      <li key={folder.id}>
                        <Link
                          className={styles.row}
                          href={`/files?path=${encodeURIComponent(folder.path)}`}
                        >
                          <Icon name="folder" />
                          <span className={styles.name}>{folder.name}</span>
                        </Link>
                      </li>
                    ))}
                  </ul>
                </section>
              ) : null}
              {glance.shares.length > 0 ? (
                <section aria-labelledby="shared-heading">
                  <h2 id="shared-heading" className={styles.heading}>
                    Shared now
                  </h2>
                  <ul className={styles.list}>
                    {glance.shares.slice(0, SHARES_SHOWN).map((share) => (
                      <li key={share.id}>
                        <Link className={styles.row} href="/shared">
                          <span className={styles.name}>{share.itemName}</span>
                          <span className={styles.note}>
                            {share.expiresAt ? `until ${formatDate(share.expiresAt)}` : "no expiry"}
                          </span>
                        </Link>
                      </li>
                    ))}
                  </ul>
                </section>
              ) : null}
            </div>
          ) : null}
        </>
      ) : (
        <>
          <PageHeader title="HomeCloud" />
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
function summary({ photos, videos, more }: Glance) {
  // Counted from one page of the timeline. Past that, the true thing to
  // say is that there are more than a page's worth, not a wrong number.
  const media = more
    ? [`More than ${PHOTO_PAGE_SIZE} photos and videos`]
    : [
        photos === null ? null : plural(photos, "photo", "photos"),
        videos ? plural(videos, "video", "videos") : null,
      ];
  const parts = media.filter(Boolean);

  const where = "Kept on your own server.";
  if (parts.length === 0) {
    return where;
  }
  return `${parts.join(" and ")}. ${where}`;
}
