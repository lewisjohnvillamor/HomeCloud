"use client";

import Link from "next/link";
import { useCallback, useEffect, useState } from "react";
import type { ApiResult } from "@/lib/api/client";
import { useAsyncData } from "@/lib/hooks/use-async-data";
import { Button } from "@/components/ui/button";
import { Icon } from "@/components/ui/icon";
import { DriveSection } from "@/components/drive/drive-section";
import { PasskeySection } from "@/components/passkeys/passkey-section";
import { PeopleSection } from "@/components/people/people-section";
import { RecoverySection } from "@/components/session/recovery-section";
import { AiSection } from "@/components/ai/ai-section";
import { HiddenMemoriesSection } from "@/components/memories/hidden-memories-section";
import { DuplicateSection } from "@/components/files/duplicate-section";
import { RequestSection } from "@/components/share/request-section";
import { TvSection } from "@/components/tv/tv-section";
import { EmptyState, ErrorState, PendingState } from "@/components/ui/states";
import {
  useActiveLibrary,
  useSession,
  useCanChange,
} from "@/components/session/session-provider";
import {
  fetchScanStatus,
  fetchSharesForLibrary,
  fetchTrash,
  deleteForever,
  restoreItem,
  revokeShare,
  startScan,
} from "@/lib/api/endpoints";
import type { ApiProblem } from "@/lib/api/problem";
import type { Item, ScanStatus, Share } from "@/lib/api/types";
import { formatBytes, formatDate } from "@/lib/format";
import styles from "./more.module.css";

/** How often a running scan is re-checked. Slow enough to stay quiet. */
const SCAN_POLL_MS = 1500;

/** What the More page needs in one look at the server. */
type Overview = { scan: ScanStatus | null; trash: Item[]; shares: Share[] };

export default function MorePage() {
  const { state, signOut } = useSession();
  const library = useActiveLibrary();
  const canChange = useCanChange();

  const [problem, setProblem] = useState<ApiProblem | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  const libraryId = library?.id ?? null;

  const load = useCallback(
    async (signal: AbortSignal): Promise<ApiResult<Overview>> => {
      if (!libraryId) {
        return { ok: true, data: { scan: null, trash: [], shares: [] } };
      }

      const [scan, trash, shares] = await Promise.all([
        fetchScanStatus(libraryId, { signal }),
        fetchTrash(libraryId, { signal }),
        fetchSharesForLibrary(libraryId, { signal }),
      ]);

      if (!scan.ok) {
        return scan;
      }
      if (!trash.ok) {
        return trash;
      }
      if (!shares.ok) {
        return shares;
      }

      return {
        ok: true,
        data: { scan: scan.data, trash: trash.data, shares: shares.data },
      };
    },
    [libraryId],
  );

  const { state: overview, reload } = useAsyncData<Overview>(load);
  const scan = overview.phase === "ready" ? overview.data.scan : null;
  const trash = overview.phase === "ready" ? overview.data.trash : null;
  const shares = overview.phase === "ready" ? overview.data.shares : null;

  // Poll only while a scan is actually running, then stop. Nothing here
  // sets state directly; the reload does it from its own callback.
  useEffect(() => {
    if (!scan?.running) {
      return;
    }

    const timer = setInterval(() => void reload(), SCAN_POLL_MS);

    return () => clearInterval(timer);
  }, [scan?.running, reload]);

  async function onScan() {
    if (!libraryId) {
      return;
    }

    setProblem(null);
    setNotice(null);
    const result = await startScan(libraryId);

    if (result.ok) {
      setNotice("Scan started. It runs in the background.");
      await reload();
    } else {
      setProblem(result.problem);
    }
  }

  async function onRevokeShare(share: Share) {
    const result = await revokeShare(share.id);

    if (result.ok) {
      setNotice(`The link to “${share.itemName}” was revoked.`);
      await reload();
    } else {
      setProblem(result.problem);
    }
  }

  async function onDeleteForever(item: Item) {
    const what = item.kind === "folder" ? " and everything in it" : "";
    if (
      !window.confirm(
        `Delete “${item.name}”${what} forever? It is removed from the disk with its earlier versions, and cannot be brought back.`,
      )
    ) {
      return;
    }

    setNotice(null);
    setProblem(null);
    const result = await deleteForever(item.id);

    if (result.ok) {
      setNotice(`“${item.name}” was deleted forever.`);
      await reload();
    } else {
      setProblem(result.problem);
    }
  }

  async function onRestore(item: Item) {
    const result = await restoreItem(item.id);

    if (result.ok) {
      setNotice(`“${item.name}” restored.`);
      await reload();
    } else {
      setProblem(result.problem);
    }
  }

  return (
    <>
      <h1>More</h1>

      {/* A failed look at the server used to leave "Loading links…" and
          "Loading the trash…" spinning for good. */}
      {overview.phase === "failed" ? (
        <ErrorState
          title="Scan status, shared links and the trash could not be loaded"
          description={overview.problem.detail}
          actionLabel="Try again"
          onAction={() => void reload({ showPending: true })}
        />
      ) : null}

      <div className={styles.grid}>
        <section className={styles.section} aria-labelledby="account-heading">
          <h2 id="account-heading" className={styles.heading}>
            Account
          </h2>
          <p className={styles.detail}>
            Signed in as{" "}
            <strong>
              {state.phase === "signed-in"
                ? (state.session.displayName ?? "this account")
                : "…"}
            </strong>
            .
          </p>
          <Button onClick={() => void signOut()}>Sign out</Button>

          <h3 className={styles.subheading}>Passkeys</h3>
          <PasskeySection />

          <h3 className={styles.subheading}>Recovery code</h3>
          <RecoverySection />
        </section>

        <section className={styles.section} aria-labelledby="library-heading">
          <h2 id="library-heading" className={styles.heading}>
            Library
          </h2>
          {library ? (
            <>
              <p className={styles.detail}>
                <strong>{library.name}</strong>
                {library.rootPath ? (
                  <>
                    {" — files live in "}
                    <code className={styles.code}>{library.rootPath}</code> on
                    the server.
                  </>
                ) : null}
              </p>
              <p className={styles.detail}>
                A scan reads that folder and updates the catalog. It never moves
                or deletes your files.
              </p>
              {canChange ? (
                <div className={styles.actions}>
                  <Button
                    variant="primary"
                    onClick={() => void onScan()}
                    disabled={scan?.running}
                  >
                    {scan?.running ? "Scanning…" : "Scan library"}
                  </Button>
                </div>
              ) : null}
              {scan?.running ? (
                <PendingState label="Scanning the library…" />
              ) : null}
              {scan && !scan.running && scan.scanned !== null ? (
                <p className={styles.detail} role="status">
                  Last scan indexed {scan.scanned} item
                  {scan.scanned === 1 ? "" : "s"}
                  {scan.missing
                    ? `, and marked ${scan.missing} as missing`
                    : ""}
                  .
                </p>
              ) : null}
              {scan?.error ? (
                <ErrorState
                  title="The last scan failed"
                  description={scan.error}
                />
              ) : null}
            </>
          ) : (
            <EmptyState
              title="No library yet"
              description="This account is not a member of any library."
            />
          )}
        </section>

        <section className={styles.section} aria-labelledby="drive-heading">
          <h2 id="drive-heading" className={styles.heading}>
            Network drive
          </h2>
          <p className={styles.detail}>
            Open the library in Finder, Windows Explorer or a phone&rsquo;s file app. Deleting there
            moves files to the trash here, and saving over a file keeps the earlier version.
          </p>
          <DriveSection
            userName={state.phase === "signed-in" ? (state.session.displayName ?? "") : ""}
          />
        </section>

        <section className={styles.section} aria-labelledby="tv-heading">
          <h2 id="tv-heading" className={styles.heading}>
            Living room
          </h2>
          <p className={styles.detail}>
            Open <code className={styles.code}>/tv</code> on a television or a
            browser connected to one. It is designed for a remote: arrows to
            move, Enter to play, Escape to go back.
          </p>
          <div className={styles.actions}>
            <a className={styles.pageLink} href="/tv">
              <Icon name="tv" />
            Open the TV view
            </a>
          </div>
        </section>

        <section className={styles.section} aria-labelledby="people-heading">
          <h2 id="people-heading" className={styles.heading}>
            People
          </h2>
          {library ? (
            <PeopleSection
              library={library.id}
              isOwner={library.role === "owner"}
            />
          ) : (
            <p className={styles.detail}>
              This account is not a member of any library.
            </p>
          )}
        </section>

        {canChange ? (
          <section
            className={styles.section}
            aria-labelledby="upload-links-heading"
          >
            <h2 id="upload-links-heading" className={styles.heading}>
              Upload links
            </h2>
            <p className={styles.detail}>
              Anyone holding one of these can send files into the folder it names,
              without an account. They cannot see what is in it, or reach anything
              else.
            </p>
            {library ? (
              <RequestSection library={library.id} />
            ) : (
              <p className={styles.detail}>
                This account is not a member of any library.
              </p>
            )}
          </section>
        ) : null}

        <section
          className={styles.section}
          aria-labelledby="televisions-heading"
        >
          <h2 id="televisions-heading" className={styles.heading}>
            Televisions
          </h2>
          {library ? (
            <TvSection library={library.id} />
          ) : (
            <p className={styles.detail}>
              This account is not a member of any library.
            </p>
          )}
        </section>

        <section className={styles.section} aria-labelledby="shares-heading">
          <h2 id="shares-heading" className={styles.heading}>
            Shared links
          </h2>
          <p className={styles.detail}>
            Anyone holding one of these links can read that item without signing
            in. Revoking a link takes effect immediately.
          </p>
          {overview.phase === "loading" ? <PendingState label="Loading links…" /> : null}
          {shares?.length === 0 ? (
            <p className={styles.detail}>Nothing in this library is shared.</p>
          ) : null}
          {shares && shares.length > 0 ? (
            <ul className={styles.trashList}>
              {shares.map((share) => (
                <li key={share.id} className={styles.trashItem}>
                  <span>
                    <span className={styles.trashName}>{share.itemName}</span>
                    <span className={styles.detail}>
                      {" "}
                      {share.expiresAt
                        ? `expires ${formatDate(share.expiresAt)}`
                        : "no expiry"}{" "}
                      · opened {share.accessCount} time
                      {share.accessCount === 1 ? "" : "s"}
                    </span>
                  </span>
                  {canChange ? (
                    <Button
                      variant="quiet"
                      onClick={() => void onRevokeShare(share)}
                    >
                      Revoke
                      <span className={styles.hidden}>
                        {" "}
                        the link to {share.itemName}
                      </span>
                    </Button>
                  ) : null}
                </li>
              ))}
            </ul>
          ) : null}
        </section>

        <section className={styles.section} aria-labelledby="hidden-memories-heading">
        <h2 id="hidden-memories-heading" className={styles.heading}>
          Hidden memories
        </h2>
        <p className={styles.detail}>
          Memories you dismissed on the home screen. Hiding one never hid the photographs —
          they stayed exactly where they were.
        </p>
        {library ? (
          <HiddenMemoriesSection library={library.id} />
        ) : (
          <p className={styles.detail}>This account is not a member of any library.</p>
        )}
      </section>

      {canChange ? (
        <section className={styles.section} aria-labelledby="backup-heading">
          <h2 id="backup-heading" className={styles.heading}>
            Phone backup
          </h2>
          <p className={styles.detail}>
            Send a phone&rsquo;s photographs here, skipping everything already saved. Open this
            on the phone itself — a web page cannot reach its camera roll from another device.
          </p>
          <Link className={styles.pageLink} href="/backup">
            <Icon name="upload" />
            Back up this phone
          </Link>
        </section>
      ) : null}

      <section className={styles.section} aria-labelledby="ai-heading">
        <h2 id="ai-heading" className={styles.heading}>
          Private AI
        </h2>
        <p className={styles.detail}>
          Off unless you turn it on. Everything runs on this machine — nothing is sent
          anywhere, and no account is needed.
        </p>
        {library ? (
          <AiSection library={library.id} isOwner={library.role === "owner"} />
        ) : (
          <p className={styles.detail}>This account is not a member of any library.</p>
        )}
      </section>

      {canChange ? (
        <section className={styles.section} aria-labelledby="duplicates-heading">
          <h2 id="duplicates-heading" className={styles.heading}>
            Duplicates
          </h2>
          <p className={styles.detail}>
            Files that are byte-for-byte the same, wherever they sit. Nothing is removed for
            you — the copies are listed and you decide.
          </p>
          {library ? (
            <DuplicateSection library={library.id} />
          ) : (
            <p className={styles.detail}>This account is not a member of any library.</p>
          )}
        </section>
      ) : null}

      <section className={styles.section} aria-labelledby="trash-heading">
          <h2 id="trash-heading" className={styles.heading}>
            Trash
          </h2>
          <p className={styles.detail}>
            Deleted items are moved into a folder inside your library and stay
            on disk, taking up room, until you delete them forever.
          </p>
          {overview.phase === "loading" ? <PendingState label="Loading the trash…" /> : null}
          {trash?.length === 0 ? (
            <p className={styles.detail}>The trash is empty.</p>
          ) : null}
          {trash && trash.length > 0 ? (
            <ul className={styles.trashList}>
              {trash.map((item) => (
                <li key={item.id} className={styles.trashItem}>
                  <span>
                    <span className={styles.trashName}>{item.name}</span>
                    <span className={styles.detail}>
                      {" "}
                      {item.kind === "folder"
                        ? "Folder"
                        : formatBytes(item.sizeBytes)}{" "}
                      · {item.path}
                    </span>
                  </span>
                  {canChange ? (
                    <span>
                      <Button variant="quiet" onClick={() => void onRestore(item)}>
                        Restore<span className={styles.hidden}> {item.name}</span>
                      </Button>
                      <Button variant="quiet" onClick={() => void onDeleteForever(item)}>
                        Delete forever<span className={styles.hidden}>: {item.name}</span>
                      </Button>
                    </span>
                  ) : null}
                </li>
              ))}
            </ul>
          ) : null}
        </section>
      </div>

      {notice ? (
        <p className={styles.detail} role="status">
          {notice}
        </p>
      ) : null}
      {problem ? (
        <ErrorState title="That did not work" description={problem.detail} />
      ) : null}
    </>
  );
}
