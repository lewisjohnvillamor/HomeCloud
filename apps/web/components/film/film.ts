import type { CSSProperties } from "react";
import type { Item } from "@/lib/api/types";
import styles from "./film.module.css";

/** What a picture is taken to be until its real shape is known. */
const UNKNOWN = 3 / 2;

/** Past these a frame is a sliver or a ribbon, and is cropped instead. */
const NARROWEST = 0.55;
const WIDEST = 2.4;

/** Width over height, as the frame that will hold it should be. */
export function shapeOf(item: Pick<Item, "width" | "height" | "isVideo">): number {
  if (!item.width || !item.height) return item.isVideo ? 16 / 9 : UNKNOWN;
  return Math.min(WIDEST, Math.max(NARROWEST, item.width / item.height));
}

/** Sizes one frame. The strip it is on does the rest. */
export function frameStyle(item: Pick<Item, "width" | "height" | "isVideo">): CSSProperties {
  return { "--shape": shapeOf(item).toFixed(4) } as CSSProperties;
}

/** Whether there is room above a frame for more than its number. */
export function isWide(item: Pick<Item, "width" | "height" | "isVideo">): boolean {
  return shapeOf(item) > 1.1;
}

export { styles as film };
