"use client";

import * as Radix from "@radix-ui/react-dialog";
import { useEffect, useRef, useState, type KeyboardEvent } from "react";
import { Button, buttonStyles } from "@/components/ui/button";
import { Icon } from "@/components/ui/icon";
import { Hidden } from "@/components/ui/visually-hidden";
import { contentUrl, thumbnailUrl } from "@/lib/api/endpoints";
import type { Item } from "@/lib/api/types";
import { formatBytes, formatDate } from "@/lib/format";
import { isAudio, isText } from "@/lib/kind";
import styles from "./viewer.module.css";

/** How much of a text file is shown; a log can be gigabytes. */
const TEXT_PREVIEW_BYTES = 200_000;

/** How far a finger travels sideways before it means "next". */
const SWIPE_PX = 50;

/**
 * Looking at a file without leaving the page or downloading it.
 *
 * Photos, videos, music and text are shown; anything else says it cannot
 * be, and offers the download. Arrow keys, the buttons and a swipe move
 * through the files it was opened from, and Escape goes back to the same
 * place in the list.
 */
export function Viewer({
  items,
  open,
  onOpen,
  onClose,
  favorites,
  onToggleFavorite,
}: {
  /** What next and previous move through, in the order shown behind. */
  items: readonly Item[];
  open: string;
  onOpen: (id: string) => void;
  onClose: () => void;
  favorites?: ReadonlySet<string>;
  onToggleFavorite?: (item: Item) => void;
}) {
  const index = items.findIndex((item) => item.id === open);
  const item = items[index];
  const previous = items[index - 1];
  const next = items[index + 1];
  const [details, setDetails] = useState(false);
  const touch = useRef<{ x: number; y: number } | null>(null);

  // The one after this is probably next, so it is already here when it
  // is asked for.
  const upcoming = next?.isImage ? next.id : null;
  useEffect(() => {
    if (upcoming) new Image().src = thumbnailUrl(upcoming, "large");
  }, [upcoming]);

  // What was open may have gone, removed from the list behind it.
  useEffect(() => {
    if (!item) onClose();
  }, [item, onClose]);
  if (!item) return null;

  function onKeyDown(event: KeyboardEvent) {
    // In a video or a sound the arrows move through it.
    if ((event.target as HTMLElement).closest("video, audio")) return;
    if (event.key === "ArrowRight" && next) onOpen(next.id);
    else if (event.key === "ArrowLeft" && previous) onOpen(previous.id);
    else return;
    event.preventDefault();
  }

  const starred = favorites?.has(item.id) ?? false;

  return (
    <Radix.Root open onOpenChange={(shown) => (shown ? undefined : onClose())}>
      <Radix.Portal>
        <Radix.Content
          className={styles.viewer}
          aria-describedby={undefined}
          onKeyDown={onKeyDown}
          onTouchStart={(event) => {
            const at = event.touches.length === 1 ? event.touches[0] : undefined;
            touch.current = at ? { x: at.clientX, y: at.clientY } : null;
          }}
          onTouchEnd={(event) => {
            const from = touch.current;
            const to = event.changedTouches[0];
            touch.current = null;
            if (!from || !to || (event.target as HTMLElement).closest("video, audio, pre")) return;
            const across = to.clientX - from.x;
            if (Math.abs(across) < SWIPE_PX || Math.abs(across) < Math.abs(to.clientY - from.y)) {
              return;
            }
            const towards = across < 0 ? next : previous;
            if (towards) onOpen(towards.id);
          }}
        >
          <header className={styles.bar}>
            <Radix.Close asChild>
              <Button variant="quiet" className={styles.tool} aria-label="Close" title="Close">
                <Icon name="close" />
              </Button>
            </Radix.Close>
            <Radix.Title className={styles.title}>{item.name}</Radix.Title>
            <span className={styles.count}>
              {index + 1} of {items.length}
            </span>
            {onToggleFavorite && (item.isImage || item.isVideo) ? (
              <Button
                variant="quiet"
                className={styles.tool}
                aria-pressed={starred}
                aria-label="Favorite"
                title="Favorite"
                onClick={() => onToggleFavorite(item)}
              >
                <Icon name={starred ? "star-filled" : "star"} />
              </Button>
            ) : null}
            <Button
              variant="quiet"
              className={styles.tool}
              aria-expanded={details}
              aria-label="Details"
              title="Details"
              onClick={() => setDetails((shown) => !shown)}
            >
              <Icon name="info" />
            </Button>
            <a
              className={`${buttonStyles.button} ${buttonStyles.quiet} ${styles.tool}`}
              href={contentUrl(item.id)}
              download={item.name}
              aria-label="Download"
              title="Download"
            >
              <Icon name="download" />
            </a>
          </header>

          <div className={styles.stage}>
            <Preview key={item.id} item={item} />
            {previous ? (
              <button
                type="button"
                className={`${styles.step} ${styles.previous}`}
                onClick={() => onOpen(previous.id)}
              >
                <Icon name="previous" />
                <Hidden>Previous</Hidden>
              </button>
            ) : null}
            {next ? (
              <button
                type="button"
                className={`${styles.step} ${styles.next}`}
                onClick={() => onOpen(next.id)}
              >
                <Icon name="next" />
                <Hidden>Next</Hidden>
              </button>
            ) : null}
          </div>

          {details ? <Details item={item} /> : null}
        </Radix.Content>
      </Radix.Portal>
    </Radix.Root>
  );
}

function Preview({ item }: { item: Item }) {
  const [broken, setBroken] = useState(false);

  if (item.isImage && !broken) {
    return (
      // The optimizer cannot reach a private, session-protected origin.
      // eslint-disable-next-line @next/next/no-img-element
      <img
        className={styles.image}
        // The largest preview rather than the original: it is there at
        // once over a slow connection, and every browser can show it,
        // which is not so of what every camera writes.
        src={thumbnailUrl(item.id, "large")}
        alt={item.name}
        onError={() => setBroken(true)}
      />
    );
  }
  if (item.isVideo && !broken) {
    return (
      <video
        className={styles.image}
        src={contentUrl(item.id)}
        poster={thumbnailUrl(item.id, "large")}
        controls
        autoPlay
        playsInline
        onError={() => setBroken(true)}
      />
    );
  }
  if (isAudio(item) && !broken) {
    return <audio src={contentUrl(item.id)} controls autoPlay onError={() => setBroken(true)} />;
  }
  if (isText(item) && !broken) {
    return <TextPreview item={item} onFail={() => setBroken(true)} />;
  }

  const readable = item.contentType === "application/pdf";
  return (
    <div className={styles.none}>
      <Icon name="file" className={styles.noneIcon} />
      <p>
        {readable
          ? "This document opens in a tab of its own."
          : "This kind of file cannot be shown here. Download it to open it."}
      </p>
      <a
        className={`${buttonStyles.button} ${buttonStyles.primary}`}
        href={contentUrl(item.id)}
        {...(readable ? { target: "_blank", rel: "noreferrer" } : { download: item.name })}
      >
        {readable ? "Open document" : `Download · ${formatBytes(item.sizeBytes)}`}
      </a>
    </div>
  );
}

function TextPreview({ item, onFail }: { item: Item; onFail: () => void }) {
  const [text, setText] = useState<string | null>(null);

  useEffect(() => {
    const controller = new AbortController();
    void fetch(contentUrl(item.id), {
      headers: { range: `bytes=0-${TEXT_PREVIEW_BYTES - 1}` },
      signal: controller.signal,
    })
      .then(async (response) => {
        // 416 is what an empty file answers to a range.
        if (response.status === 416) return setText("");
        if (!response.ok) return onFail();
        setText(await response.text());
      })
      .catch(() => {
        if (!controller.signal.aborted) onFail();
      });
    return () => controller.abort();
    // `onFail` is new on every render and asking again would not help.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [item.id]);

  if (text === null) return <p role="status">Opening…</p>;
  return (
    <pre className={styles.text} tabIndex={0}>
      {text || "This file is empty."}
      {item.sizeBytes > TEXT_PREVIEW_BYTES ? "\n\n… Download the file to read the rest." : ""}
    </pre>
  );
}

function Details({ item }: { item: Item }) {
  const facts: [string, string | null][] = [
    ["Taken", item.takenAt ? formatDate(item.takenAt) : null],
    ["Camera", item.camera],
    [
      "Place",
      item.latitude !== null && item.longitude !== null
        ? `${item.latitude.toFixed(4)}, ${item.longitude.toFixed(4)}`
        : null,
    ],
    ["Changed", item.modifiedAt ? formatDate(item.modifiedAt) : null],
    ["Size", formatBytes(item.sizeBytes)],
    ["Where", item.path],
  ];

  return (
    <dl className={styles.details} aria-label="Details">
      {facts.map(([name, value]) =>
        value ? (
          <div key={name}>
            <dt>{name}</dt>
            <dd>{value}</dd>
          </div>
        ) : null,
      )}
    </dl>
  );
}
