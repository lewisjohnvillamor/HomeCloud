"use client";

import { useCallback, useEffect, useId, useState } from "react";
import { confirmThat } from "@/components/ui/ask";
import { Button } from "@/components/ui/button";
import form from "@/components/ui/form.module.css";
import { Icon } from "@/components/ui/icon";
import rows from "@/components/ui/rows.module.css";
import { ErrorState, PendingState } from "@/components/ui/states";
import { fetchServerBackup, startServerBackup, updateServerBackup } from "@/lib/api/endpoints";
import type { ApiResult } from "@/lib/api/client";
import type { ApiProblem } from "@/lib/api/problem";
import type { BackupRun, ServerBackup } from "@/lib/api/types";
import { formatBytes, formatDate } from "@/lib/format";
import { useAsyncData } from "@/lib/hooks/use-async-data";
import styles from "./server-backup.module.css";

/** How often a running backup is looked at. */
const POLL_MS = 2000;

/** When it runs until someone chooses: three in the morning, here. */
const NIGHT = 3;

const KEEP = [
  { days: 7, label: "A week" },
  { days: 30, label: "A month" },
  { days: 90, label: "Three months" },
  { days: 365, label: "A year" },
];

const PHASES: Record<string, string> = {
  looking: "Looking for what changed…",
  copying: "Copying files…",
  records: "Copying accounts and albums, and restoring them to try them out…",
  checking: "Reading copies back from the backup disk…",
};

/**
 * Backing the whole server up, for its owner.
 *
 * "Backed up" is said only of a backup whose database was restored and
 * whose files had no problems. Anything less says what is missing.
 */
export function ServerBackupSection() {
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<ApiProblem | null>(null);
  const load = useCallback((signal: AbortSignal) => fetchServerBackup({ signal }), []);
  const { state, reload } = useAsyncData<ServerBackup>(load);
  const running = state.phase === "ready" && state.data.running !== null;

  useEffect(() => {
    if (!running) {
      return;
    }
    const timer = setInterval(() => void reload(), POLL_MS);

    return () => clearInterval(timer);
  }, [running, reload]);

  async function send(request: Promise<ApiResult<ServerBackup>>) {
    setBusy(true);
    setProblem(null);
    const result = await request;
    if (!result.ok) {
      setProblem(result.problem);
    }
    await reload();
    setBusy(false);
  }

  async function onTurnOn() {
    setBusy(true);
    setProblem(null);
    const never = state.phase === "ready" && state.data.last === null;
    const result = await updateServerBackup({
      enabled: true,
      minuteUtc: never ? utcMinute(NIGHT) : undefined,
    });
    // The first one starts now, not tonight: until then there is none.
    const first = result.ok && never ? await startServerBackup() : result;
    if (!first.ok) {
      setProblem(first.problem);
    }
    await reload();
    setBusy(false);
  }

  if (state.phase === "loading") {
    return <PendingState label="Looking at the backup…" />;
  }

  if (state.phase === "failed") {
    return (
      <ErrorState
        title="The backup could not be looked up"
        description={state.problem.detail}
        actionLabel="Try again"
        onAction={() => void reload({ showPending: true })}
      />
    );
  }

  const backup = state.data;

  if (backup.place === "unset") {
    return (
      <>
        <p className={styles.headline}>This server is not backed up.</p>
        <p className={rows.meta}>
          It needs a place to back up to, best a disk that is not the one your files are on. Put
          its folder in <code>HOMECLOUD_BACKUP</code> in the server’s <code>.env</code> file, and
          restart HomeCloud. “Back up” in the installation guide has the steps.
        </p>
      </>
    );
  }

  async function onStartOver() {
    const sure = await confirmThat({
      title: "Start a new backup here?",
      detail:
        "Do this only if the old backup is gone for good. If its disk is just not plugged in, plug it in instead: this would fill the server’s own disk.",
      action: "Start a new backup",
      danger: true,
    });
    if (sure) {
      await send(startServerBackup({ startOver: true }));
    }
  }

  async function onAcceptGone() {
    const sure = await confirmThat({
      title: "Were those files meant to go?",
      detail: `The backup will follow. What it has of them now stays on the backup disk until its backups are ${backup.keepDays} days old.`,
      action: "Yes, back up what is left",
      danger: true,
    });
    if (sure) {
      await send(startServerBackup({ acceptGone: true }));
    }
  }

  const cannot = backup.place === "missing" || backup.place === "unusable";

  return (
    <>
      {backup.running ? <Running running={backup.running} /> : <Status backup={backup} />}

      {cannot ? (
        <ErrorState
          title={backup.place === "missing" ? "The backup disk is not there" : "The backup folder cannot be used"}
          description={backup.placeDetail ?? "Check the folder in the server’s settings."}
          actionLabel="Look again"
          onAction={() => void reload()}
        />
      ) : null}
      {!cannot && !backup.running && backup.last?.error ? (
        <ErrorState title="The last backup did not finish" description={backup.last.error} />
      ) : null}
      {!cannot && backup.sameDisk ? (
        <p className={rows.meta}>
          This is on the same disk as your files. It helps if you lose a file, but not if you lose
          the disk.
        </p>
      ) : null}

      <div className={rows.actions}>
        {backup.enabled ? null : (
          <Button variant="primary" onClick={() => void onTurnOn()} disabled={busy || cannot}>
            Turn on daily backup
          </Button>
        )}
        <Button
          onClick={() => void send(startServerBackup())}
          disabled={busy || cannot || backup.running !== null}
        >
          <Icon name="backup" />
          Back up now
        </Button>
        {backup.last?.errorKind === "mostly_gone" && !backup.running ? (
          <Button onClick={() => void onAcceptGone()} disabled={busy || cannot}>
            Those files are meant to be gone
          </Button>
        ) : null}
        {backup.place === "missing" ? (
          <Button onClick={() => void onStartOver()} disabled={busy}>
            Start a new backup here
          </Button>
        ) : null}
        {backup.enabled ? (
          <Button
            variant="quiet"
            onClick={() => void send(updateServerBackup({ enabled: false }))}
            disabled={busy}
          >
            Turn off daily backup
          </Button>
        ) : null}
      </div>

      {backup.enabled ? (
        <Choices
          backup={backup}
          busy={busy}
          onChange={(change) => void send(updateServerBackup(change))}
        />
      ) : null}

      {problem ? <ErrorState title="That did not work" description={problem.detail} /> : null}

      {backup.place === "ready" ? (
        <p className={rows.meta}>
          On the backup disk, <code>homecloud-backup/files</code> has your files as ordinary files,
          so you can copy one back without HomeCloud. The backup is not encrypted.
          {backup.freeBytes !== null ? ` ${formatBytes(backup.freeBytes)} is free there.` : ""}
        </p>
      ) : null}
    </>
  );
}

function Running({ running }: { running: NonNullable<ServerBackup["running"]> }) {
  const label = PHASES[running.phase] ?? "Backing up…";
  const measured = running.totalBytes > 0;

  return (
    <div className={styles.status}>
      <PendingState label={label} />
      {measured ? (
        <>
          <progress
            className={styles.meter}
            aria-label={label}
            value={running.doneBytes}
            max={running.totalBytes}
          />
          <p className={rows.meta}>
            {formatBytes(running.doneBytes)} of {formatBytes(running.totalBytes)}. You can leave
            this page.
          </p>
        </>
      ) : null}
    </div>
  );
}

function when(iso: string | null): string {
  if (!iso) {
    return "";
  }
  const time = new Date(iso).toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" });
  return `${formatDate(iso)} at ${time}`;
}

function files(count: number): string {
  return `${count.toLocaleString()} ${count === 1 ? "file" : "files"}`;
}

function Status({ backup }: { backup: ServerBackup }) {
  const { last, lastGoodAt, kept, oldest } = backup;

  if (!last) {
    return <p className={styles.headline}>This server has not been backed up yet.</p>;
  }

  return (
    <div className={styles.status} role="status">
      <p className={styles.headline}>
        {lastGoodAt
          ? `Backed up and checked on ${when(lastGoodAt)}.`
          : "This server has no backup without problems yet."}
      </p>
      {last.state === "done" ? <p className={rows.meta}>{whatWasDone(last)}</p> : null}
      {last.state === "problems" ? (
        <>
          <p>
            The backup on {when(last.finishedAt)} has {files(last.files)}, and{" "}
            {last.problemCount === 1 ? "one problem" : `${last.problemCount} problems`}.
          </p>
          <details className={styles.problems}>
            <summary>What went wrong</summary>
            <ul>
              {last.problems.map((one, index) => (
                <li key={index}>{one}</li>
              ))}
              {last.problemCount > last.problems.length ? (
                <li>and {last.problemCount - last.problems.length} more</li>
              ) : null}
            </ul>
          </details>
        </>
      ) : null}
      {kept > 1 && oldest ? (
        <p className={rows.meta}>
          You can go back to any of {kept} backups, the oldest from {formatDate(oldest)}.
        </p>
      ) : null}
    </div>
  );
}

/** Only what was really done, and what is still to do. */
function whatWasDone(run: BackupRun): string {
  const said = [
    `${files(run.files)}, ${formatBytes(run.bytes)}; ${run.copiedFiles.toLocaleString()} new or changed.`,
    "Accounts and albums were restored into an empty database to check them.",
  ];
  if (run.checkedFiles > 0) {
    said.push(`${files(run.checkedFiles)} were read back from the backup disk and matched.`);
  }
  if (run.uncheckedFiles > 0) {
    said.push(`${files(run.uncheckedFiles)} are still to be read back, over the next backups.`);
  }
  if (run.leftOut > 0) {
    said.push(`${files(run.leftOut)} that are links or devices were left out.`);
  }
  return said.join(" ");
}

function Choices({
  backup,
  busy,
  onChange,
}: {
  backup: ServerBackup;
  busy: boolean;
  onChange: (change: { minuteUtc?: number; keepDays?: number }) => void;
}) {
  const id = useId();
  const hour = localHour(backup.minuteUtc);
  const keep = KEEP.some((one) => one.days === backup.keepDays)
    ? KEEP
    : [...KEEP, { days: backup.keepDays, label: `${backup.keepDays} days` }];

  return (
    <div className={styles.choices}>
      <div className={form.field}>
        <label className={form.label} htmlFor={`${id}-hour`}>
          Every day at
        </label>
        <select
          id={`${id}-hour`}
          className={form.select}
          value={hour}
          disabled={busy}
          onChange={(event) => onChange({ minuteUtc: utcMinute(Number(event.target.value)) })}
        >
          {Array.from({ length: 24 }, (_, one) => (
            <option key={one} value={one}>
              {new Date(2026, 0, 1, one).toLocaleTimeString(undefined, {
                hour: "numeric",
                minute: "2-digit",
              })}
            </option>
          ))}
        </select>
      </div>
      <div className={form.field}>
        <label className={form.label} htmlFor={`${id}-keep`}>
          Keep old versions and deleted files for
        </label>
        <select
          id={`${id}-keep`}
          className={form.select}
          value={backup.keepDays}
          disabled={busy}
          onChange={(event) => onChange({ keepDays: Number(event.target.value) })}
        >
          {keep.map((one) => (
            <option key={one.days} value={one.days}>
              {one.label}
            </option>
          ))}
        </select>
      </div>
    </div>
  );
}

/** The server keeps its clock in UTC; people do not. */
function localHour(minuteUtc: number): number {
  const at = new Date();
  at.setUTCHours(0, minuteUtc, 0, 0);
  return at.getHours();
}

function utcMinute(hour: number): number {
  const at = new Date();
  at.setHours(hour, 0, 0, 0);
  return at.getUTCHours() * 60 + at.getUTCMinutes();
}
