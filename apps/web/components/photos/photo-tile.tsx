"use client";

import { film, frameStyle, isWide } from "@/components/film/film";
import { Ring } from "@/components/film/ring";
import { Icon } from "@/components/ui/icon";
import type { Item } from "@/lib/api/types";
import { contentUrl, thumbnailUrl } from "@/lib/api/endpoints";
import { formatTaken } from "@/lib/format";
import hidden from "@/components/ui/visually-hidden.module.css";
import styles from "./photo-grid.module.css";

/**
 * What a photo says about itself, for the tile's hover text: the day it
 * was taken and what took it, when the camera recorded either.
 */
function details(photo: Item): string {
  const parts = [photo.name];

  if (photo.takenAt) {
    parts.push(formatTaken(photo.takenAt));
  }
  if (photo.camera) {
    parts.push(photo.camera);
  }

  return parts.join(" · ");
}

/** The day, short enough for the edge of the film. */
function shortDay(photo: Item): string | null {
  const date = new Date(photo.takenAt ?? photo.modifiedAt ?? Number.NaN);
  return Number.isNaN(date.getTime())
    ? null
    : date.toLocaleDateString(undefined, {
        day: "numeric",
        month: "short",
        timeZone: photo.takenAt ? "UTC" : undefined,
      });
}

/**
 * One frame on a strip of film.
 *
 * Two modes, because a photo grid is used two ways: normally a tile is a
 * link that opens it, and while a selection is being made it
 * is a checkbox. Making that one component keeps the two from drifting
 * apart in size, focus behaviour, or what the caption says.
 */
export function PhotoTile({
  photo,
  number,
  selecting,
  selected,
  favorite,
  onToggleSelected,
  onToggleFavorite,
  onOpen,
  action,
}: {
  photo: Item;
  /** Which frame it is, counting along the strip. */
  number: number;
  selecting?: boolean;
  selected?: boolean;
  favorite?: boolean;
  onToggleSelected?: (photo: Item) => void;
  onToggleFavorite?: (photo: Item) => void;
  /** Shows it here. Without this, or in a new tab, the link does. */
  onOpen?: (photo: Item) => void;
  /** An extra control, such as "remove from this album". */
  action?: { label: string; onAction: (photo: Item) => void };
}) {
  const picture = (
    <>
      {/* eslint-disable-next-line @next/next/no-img-element -- the
          optimizer cannot reach a private, session-protected origin. */}
      <img
        className={styles.image}
        src={thumbnailUrl(photo.id, "small")}
        srcSet={`${thumbnailUrl(photo.id, "small")} 1x, ${thumbnailUrl(photo.id, "medium")} 2x`}
        // Empty: the caption beside it is the name. With both, a screen
        // reader said every file name twice.
        alt=""
        loading="lazy"
        decoding="async"
      />
      {photo.isVideo ? (
        <span className={styles.videoBadge}>
          <Icon name="play" />
        </span>
      ) : null}
      <span className={styles.caption}>
        {photo.isVideo ? `Video · ${photo.name}` : photo.name}
      </span>
    </>
  );

  return (
    <li className={`${film.frame} ${styles.cell}`} style={frameStyle(photo)}>
      <span className={film.edge} aria-hidden="true">
        <span>{number}</span>
        {isWide(photo) ? <span>{shortDay(photo)}</span> : null}
      </span>
      {favorite ? <Ring /> : null}
      {selecting ? (
        <button
          type="button"
          className={styles.tile}
          aria-pressed={selected ? "true" : "false"}
          data-selected={selected ? "true" : undefined}
          title={details(photo)}
          onClick={() => onToggleSelected?.(photo)}
        >
          {picture}
          <span className={styles.check}>{selected ? <Icon name="check" /> : null}</span>
        </button>
      ) : (
        <a
          className={styles.tile}
          href={contentUrl(photo.id)}
          title={details(photo)}
          onClick={(event) => {
            // Still a link: a middle click or Ctrl opens it on its own.
            if (!onOpen || event.metaKey || event.ctrlKey || event.shiftKey) return;
            event.preventDefault();
            onOpen(photo);
          }}
        >
          {picture}
        </a>
      )}

      {onToggleFavorite && !selecting ? (
        <button
          type="button"
          className={styles.star}
          aria-pressed={favorite ? "true" : "false"}
          onClick={() => onToggleFavorite(photo)}
        >
          <Icon name={favorite ? "star-filled" : "star"} />
          <span className={hidden.hidden}>
            {favorite ? `Remove ${photo.name} from favorites` : `Add ${photo.name} to favorites`}
          </span>
        </button>
      ) : null}

      {action && !selecting ? (
        <button
          type="button"
          className={styles.remove}
          onClick={() => action.onAction(photo)}
        >
          <Icon name="close" />
          <span className={hidden.hidden}>
            {action.label} {photo.name}
          </span>
        </button>
      ) : null}
    </li>
  );
}
