"use client";

import Link from "next/link";
import { useCallback, useState } from "react";
import { buttonStyles } from "@/components/ui/button";
import { Icon } from "@/components/ui/icon";
import { fetchServerBackup } from "@/lib/api/endpoints";
import type { ServerBackup } from "@/lib/api/types";
import { formatDate } from "@/lib/format";
import { useAsyncData } from "@/lib/hooks/use-async-data";
import styles from "./server-backup.module.css";

/** A night or two can go wrong without anyone having to know. */
const LATE_MS = 3 * 24 * 60 * 60 * 1000;

/**
 * Says on Home that the daily backup has stopped working. Nobody goes to
 * look at a page of settings that has been fine for a year.
 */
export function BackupNotice() {
  const [now] = useState(() => Date.now());
  const load = useCallback((signal: AbortSignal) => fetchServerBackup({ signal }), []);
  const { state } = useAsyncData<ServerBackup>(load);

  if (state.phase !== "ready" || !isLate(state.data, now)) {
    return null;
  }

  return (
    <p className={styles.notice} role="status">
      <Icon name="alert" />
      <span>
        {state.data.lastGoodAt
          ? `This server was last backed up on ${formatDate(state.data.lastGoodAt)}.`
          : "This server has not been backed up yet."}
      </span>
      <Link className={buttonStyles.button} href="/settings/backup">
        See what is wrong
      </Link>
    </p>
  );
}

function isLate(backup: ServerBackup, now: number): boolean {
  if (!backup.enabled || backup.running || !backup.last) {
    return false;
  }
  return !backup.lastGoodAt || now - Date.parse(backup.lastGoodAt) > LATE_MS;
}
