"use client";

import { useState } from "react";
import { Icon } from "@/components/ui/icon";
import { thumbnailUrl } from "@/lib/api/endpoints";
import type { Item } from "@/lib/api/types";
import { kindIcon } from "@/lib/kind";
import styles from "./item-picture.module.css";

/**
 * The square at the start of anything that stands for a file: its own
 * picture when it has one, otherwise a drawing of what kind it is. Used
 * by the file list, search, home and the trash, so a thing looks the
 * same wherever it is met.
 */
export function ItemPicture({
  item,
  size = "small",
  whole = false,
  src,
}: {
  item: Pick<Item, "id" | "name" | "kind" | "contentType" | "isImage" | "isVideo">;
  /** `small` for a row, `large` to fill a tile. */
  size?: "small" | "large";
  /** All of it, rather than as much as fills the space. */
  whole?: boolean;
  /** Where its picture is, when not at its usual, signed-in address. */
  src?: string;
}) {
  // A picture that cannot be drawn is still a file; the browser's torn
  // page said nothing about which kind.
  const [broken, setBroken] = useState(false);

  return (
    <span className={styles.picture} data-size={size} data-kind={item.kind} data-whole={whole || undefined}>
      {(item.isImage || item.isVideo) && !broken ? (
        // The optimizer cannot reach a private, session-protected origin.
        // eslint-disable-next-line @next/next/no-img-element
        <img
          src={src ?? thumbnailUrl(item.id, size === "small" ? "small" : "medium")}
          // Decorative: the name is right beside it.
          alt=""
          loading="lazy"
          decoding="async"
          onError={() => setBroken(true)}
        />
      ) : (
        <Icon name={kindIcon(item)} />
      )}
    </span>
  );
}
