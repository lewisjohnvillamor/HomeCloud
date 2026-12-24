"use client";

import { useEffect, useSyncExternalStore } from "react";
import { Button } from "@/components/ui/button";
import { Icon } from "@/components/ui/icon";
import styles from "./toast.module.css";

type Toast = {
  id: number;
  message: string;
  failed?: boolean;
  /** One way to take it back, such as Undo. */
  action?: { label: string; run: () => void };
};

/** Long enough to read and reach Undo; failures stay until dismissed. */
const SHOWN_MS = 7000;

let toasts: readonly Toast[] = [];
let nextId = 0;
const NONE: readonly Toast[] = [];
const listeners = new Set<() => void>();

function set(next: readonly Toast[]) {
  toasts = next;
  listeners.forEach((listener) => listener());
}

/**
 * Says what just happened, wherever the person is on the page. A line at
 * the end of a long page reported it where nobody was looking.
 */
export function toast(message: string, options: Pick<Toast, "failed" | "action"> = {}) {
  set([...toasts.slice(-2), { id: nextId++, message, ...options }]);
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => void listeners.delete(listener);
}

/**
 * Where toasts appear. The region is always in the page, because a
 * screen reader only announces changes to one it already knows.
 */
export function ToastHost() {
  const shown = useSyncExternalStore(
    subscribe,
    () => toasts,
    () => NONE,
  );

  return (
    <div className={styles.region} role="status">
      {shown.map((entry) => (
        <ToastRow key={entry.id} entry={entry} />
      ))}
    </div>
  );
}

function ToastRow({ entry }: { entry: Toast }) {
  const { id, failed } = entry;
  const dismiss = () => set(toasts.filter((other) => other.id !== id));

  useEffect(() => {
    if (failed) return;
    const timer = setTimeout(
      () => set(toasts.filter((other) => other.id !== id)),
      SHOWN_MS,
    );
    return () => clearTimeout(timer);
  }, [id, failed]);

  return (
    <div className={styles.toast} data-failed={failed ? "true" : undefined}>
      <Icon name={failed ? "alert" : "check"} />
      <span className={styles.message}>{entry.message}</span>
      {entry.action ? (
        <Button
          variant="quiet"
          className={styles.action}
          onClick={() => {
            dismiss();
            entry.action?.run();
          }}
        >
          {entry.action.label}
        </Button>
      ) : null}
      <Button
        variant="quiet"
        className={styles.dismiss}
        onClick={dismiss}
        aria-label="Dismiss message"
      >
        <Icon name="close" />
      </Button>
    </div>
  );
}
