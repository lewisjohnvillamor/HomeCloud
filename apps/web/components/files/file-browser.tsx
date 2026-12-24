"use client";

import { useCallback, useEffect, useRef, useState } from "react";
import { useCanChange } from "@/components/session/session-provider";
import { Button } from "@/components/ui/button";
import { ActionMenu, type MenuAction } from "@/components/ui/action-menu";
import { Icon } from "@/components/ui/icon";
import { TransferTray, type Transfer } from "@/components/files/transfer-tray";
import { VersionDialog } from "@/components/files/version-dialog";
import { RequestDialog } from "@/components/share/request-dialog";
import { ShareDialog } from "@/components/share/share-dialog";
import { EmptyState, ErrorState, PendingState } from "@/components/ui/states";
import {
  browse as browseRequest,
  contentUrl,
  copyItem,
  createFolder,
  moveItem,
  thumbnailUrl,
  trashItem,
} from "@/lib/api/endpoints";
import { sendFile } from "@/lib/api/send-file";
import type { ApiProblem } from "@/lib/api/problem";
import type { Browse, Item } from "@/lib/api/types";
import { useAsyncData } from "@/lib/hooks/use-async-data";
import { formatBytes, formatDate, joinPath, parentOf } from "@/lib/format";
import styles from "./file-browser.module.css";

export type FileBrowserProps = {
  library: string;
  /** Current folder path, "" for the library root. */
  path: string;
  /** Called when the user navigates; the page owns the URL. */
  onNavigate: (path: string) => void;
};

/**
 * The file list.
 *
 * Everything here is a real button or link, so the whole view works from
 * the keyboard and reads correctly to a screen reader without any
 * bespoke focus management.
 */
export function FileBrowser({ library, path, onNavigate }: FileBrowserProps) {
  const canChange = useCanChange();
  const [busy, setBusy] = useState<string | null>(null);
  const [sharing, setSharing] = useState<Item | null>(null);
  const [requesting, setRequesting] = useState<Item | null>(null);
  const [history, setHistory] = useState<Item | null>(null);
  const [transfers, setTransfers] = useState<Transfer[]>([]);
  // One batch at a time: a second choice made while the first was still
  // sending replaced the tray, so the first batch went on uploading with
  // nowhere to report to, and its failures were never shown.
  const uploading = transfers.some(
    (transfer) => transfer.status === "waiting" || transfer.status === "sending",
  );
  // Leaving the page stops what it started, rather than sending on with
  // no way to see or stop it.
  const uploadAbort = useRef<AbortController | null>(null);
  useEffect(() => () => uploadAbort.current?.abort(), []);
  const [notice, setNotice] = useState<string | null>(null);
  const [problem, setProblem] = useState<ApiProblem | null>(null);
  const uploadInput = useRef<HTMLInputElement>(null);

  const load = useCallback(
    (signal: AbortSignal) => browseRequest(library, path, { signal }),
    [library, path],
  );
  const { state, reload } = useAsyncData<Browse>(load);

  const run = useCallback(
    async (
      label: string,
      action: () => Promise<{ ok: boolean; problem?: ApiProblem }>,
    ) => {
      setBusy(label);
      setProblem(null);
      setNotice(null);

      const result = await action();

      if (!result.ok && result.problem) {
        setProblem(result.problem);
      }

      await reload();
      setBusy(null);

      return result.ok;
    },
    [reload],
  );

  async function onUpload(files: FileList | null) {
    if (!files || files.length === 0) {
      return;
    }

    const chosen = Array.from(files);
    // Everything chosen is listed at once, so a person can see the whole
    // job rather than one file at a time with no idea how many are left.
    const queued: Transfer[] = chosen.map((file, index) => ({
      id: `${Date.now()}-${index}-${file.name}`,
      name: file.name,
      sizeBytes: file.size,
      sent: 0,
      status: "waiting",
    }));

    const controller = new AbortController();
    uploadAbort.current = controller;
    setTransfers(queued);
    setProblem(null);
    setNotice(null);

    function update(id: string, change: Partial<Transfer>) {
      setTransfers((current) =>
        current.map((transfer) => (transfer.id === id ? { ...transfer, ...change } : transfer)),
      );
    }

    for (const [index, file] of chosen.entries()) {
      if (controller.signal.aborted) {
        return;
      }
      const id = queued[index]?.id ?? "";
      update(id, { status: "sending" });

      const result = await sendFile(
        { library, path: joinPath(path, file.name), file },
        ({ sent }) => update(id, { sent }),
        controller.signal,
      );

      if (result.ok) {
        update(id, {
          status: "done",
          sent: file.size,
          // The server picks a free name rather than overwriting, so
          // this is where a collision becomes visible.
          landedAs: result.data.name,
        });
      } else {
        update(id, { status: "failed", detail: result.problem.detail });
      }
    }

    await reload();

    if (uploadInput.current) {
      uploadInput.current.value = "";
    }
  }

  async function onCopy(item: Item) {
    const destination = window.prompt("Copy to which path?", `${item.path}`);
    if (!destination?.trim() || destination.trim() === item.path) {
      return;
    }

    await run(`Copying ${item.name}`, async () => {
      const result = await copyItem(item.id, destination.trim());

      return result.ok ? { ok: true } : { ok: false, problem: result.problem };
    });
  }

  async function onNewFolder() {
    const name = window.prompt("Name for the new folder");
    if (!name?.trim()) {
      return;
    }

    const created = await run("Creating folder", async () => {
      const result = await createFolder(library, joinPath(path, name.trim()));

      return result.ok ? { ok: true } : { ok: false, problem: result.problem };
    });

    if (created) {
      setNotice(`Folder “${name.trim()}” created.`);
    }
  }

  async function onRename(item: Item) {
    const name = window.prompt(`Rename “${item.name}” to`, item.name);
    if (!name?.trim() || name.trim() === item.name) {
      return;
    }

    const renamed = await run("Renaming", async () => {
      const result = await moveItem(
        item.id,
        joinPath(parentOf(item.path), name.trim()),
      );

      return result.ok ? { ok: true } : { ok: false, problem: result.problem };
    });

    if (renamed) {
      setNotice(`Renamed to “${name.trim()}”.`);
    }
  }

  async function onTrash(item: Item) {
    const confirmed = window.confirm(
      `Move “${item.name}” to the trash? It stays on disk and can be restored from More.`,
    );
    if (!confirmed) {
      return;
    }

    const trashed = await run("Moving to trash", async () => {
      const result = await trashItem(item.id);

      return result.ok ? { ok: true } : { ok: false, problem: result.problem };
    });

    if (trashed) {
      setNotice(`“${item.name}” moved to the trash.`);
    }
  }

  if (state.phase === "loading") {
    return <PendingState label="Loading files…" />;
  }

  if (state.phase === "failed") {
    return (
      <ErrorState
        title="These files could not be loaded"
        description={state.problem.detail}
        actionLabel="Try again"
        onAction={() => void reload({ showPending: true })}
      />
    );
  }

  const listing = state.data;


  // Download and Share are what a row is mostly for, so they stay on it;
  // the rest live behind More. On a phone Share joins them there too.
  function rowActions(item: Item): MenuAction[] {
    const actions: MenuAction[] = [
      {
        key: "share",
        label: "Share",
        icon: "share",
        narrowOnly: true,
        onSelect: () => setSharing(item),
      },
    ];
    if (item.kind === "file") {
      actions.push(
        { key: "copy", label: "Copy", icon: "copy", onSelect: () => void onCopy(item) },
        { key: "history", label: "History", icon: "history", onSelect: () => setHistory(item) },
      );
    } else {
      actions.push({
        key: "request",
        label: "Ask for files",
        icon: "inbox",
        onSelect: () => setRequesting(item),
      });
    }
    actions.push(
      { key: "rename", label: "Rename", icon: "rename", onSelect: () => void onRename(item) },
      {
        key: "delete",
        label: "Delete",
        icon: "trash",
        danger: true,
        onSelect: () => void onTrash(item),
      },
    );
    return actions;
  }

  return (
    <div>
      {history ? (
        <VersionDialog
          item={history}
          onClose={() => setHistory(null)}
          onChanged={() => void reload()}
        />
      ) : null}

      {requesting ? (
        <RequestDialog item={requesting} onClose={() => setRequesting(null)} />
      ) : null}

      {sharing ? (
        <ShareDialog item={sharing} onClose={() => setSharing(null)} />
      ) : null}

      {canChange ? (
        <div className={styles.toolbar}>
          <Button
            variant="primary"
            onClick={() => uploadInput.current?.click()}
            disabled={Boolean(busy) || uploading}
          >
            <Icon name="upload" />
            Upload files
          </Button>
          <Button onClick={() => void onNewFolder()} disabled={Boolean(busy)}>
            <Icon name="folder" />
            New folder
          </Button>
          <input
            ref={uploadInput}
            className={styles.visuallyHidden}
            type="file"
            multiple
            aria-label="Choose files to upload"
            // The visible button beside it opens this; as a tab stop of its own it
            // was an invisible one, where focus seemed to vanish for a key press.
            tabIndex={-1}
            onChange={(event) => void onUpload(event.target.files)}
          />
        </div>
      ) : null}

      <nav className={styles.breadcrumb} aria-label="Folder path">
        <ol className={styles.breadcrumbList}>
          <li>
            {path === "" ? (
              <span className={styles.current} aria-current="page">
                Library
              </span>
            ) : (
              <button
                type="button"
                className={styles.crumbButton}
                onClick={() => onNavigate("")}
              >
                Library
              </button>
            )}
          </li>
          {listing.breadcrumb.map((crumb, index) => {
            const isCurrent = index === listing.breadcrumb.length - 1;

            return (
              <li key={crumb.path}>
                <span className={styles.breadcrumbSeparator} aria-hidden="true">
                  {" / "}
                </span>
                {isCurrent ? (
                  <span className={styles.current} aria-current="page">
                    {crumb.name}
                  </span>
                ) : (
                  <button
                    type="button"
                    className={styles.crumbButton}
                    onClick={() => onNavigate(crumb.path)}
                  >
                    {crumb.name}
                  </button>
                )}
              </li>
            );
          })}
        </ol>
      </nav>

      {busy ? <PendingState label={`${busy}…`} /> : null}

      <TransferTray transfers={transfers} onDismiss={() => setTransfers([])} />

      {notice ? (
        <p className={styles.status} role="status">
          {notice}
        </p>
      ) : null}
      {problem ? (
        <ErrorState title="That did not work" description={problem.detail} />
      ) : null}

      {listing.items.length === 0 ? (
        <EmptyState
          title="This folder is empty"
          description={
            canChange
              ? "Upload files, or copy them into the library folder on the server and run a scan from More."
              : "Nothing has been added here yet."
          }
        />
      ) : (
        <div className={styles.tableWrap}>
          <table className={styles.table}>
            <caption>
              {listing.items.length} item{listing.items.length === 1 ? "" : "s"}
            </caption>
            <thead>
              <tr>
                <th scope="col">Name</th>
                <th scope="col" className={styles.hideNarrow}>
                  Size
                </th>
                <th scope="col" className={styles.hideNarrow}>
                  Modified
                </th>
                <th scope="col">
                  <span className={styles.visuallyHidden}>Actions</span>
                </th>
              </tr>
            </thead>
            <tbody>
              {listing.items.map((item) => (
                <tr key={item.id}>
                  <td className={styles.nameCell}>
                    {item.kind === "folder" ? (
                      <button
                        type="button"
                        className={styles.name}
                        onClick={() => onNavigate(item.path)}
                      >
                        <span className={styles.kindIcon}>
                          <Icon name="folder" />
                        </span>
                        <span className={styles.nameLabel}>{item.name}</span>
                      </button>
                    ) : (
                      <span className={styles.name}>
                        {item.isImage || item.isVideo ? (
                          // The optimizer cannot reach a private,
                          // session-protected origin.
                          // eslint-disable-next-line @next/next/no-img-element
                          <img
                            className={styles.preview}
                            src={thumbnailUrl(item.id, "small")}
                            alt=""
                            loading="lazy"
                            decoding="async"
                          />
                        ) : (
                          <span className={styles.kindIcon}>
                            <Icon name="file" />
                          </span>
                        )}
                        <span className={styles.nameLabel}>{item.name}</span>
                      </span>
                    )}
                  </td>
                  <td className={`${styles.numeric} ${styles.hideNarrow}`}>
                    {item.kind === "folder" ? "—" : formatBytes(item.sizeBytes)}
                  </td>
                  <td className={`${styles.numeric} ${styles.hideNarrow}`}>
                    <time dateTime={item.modifiedAt ?? undefined}>
                      {formatDate(item.modifiedAt)}
                    </time>
                  </td>
                  <td>
                    <div className={styles.rowActions}>
                      {item.kind === "file" ? (
                        <a
                          className={styles.downloadLink}
                          href={contentUrl(item.id)}
                          download={item.name}
                        >
                          <Icon name="download" />
                          <span className={styles.actionLabel}>Download</span>
                          <span className={styles.visuallyHidden}>
                            {" "}
                            {item.name}
                          </span>
                        </a>
                      ) : null}
                      {canChange ? (
                        <Button
                          variant="quiet"
                          className={styles.wideOnly}
                          onClick={() => setSharing(item)}
                        >
                          <Icon name="share" />
                          Share
                          <span className={styles.visuallyHidden}>
                            {" "}
                            {item.name}
                          </span>
                        </Button>
                      ) : null}
                      {canChange ? <ActionMenu name={item.name} actions={rowActions(item)} /> : null}
                    </div>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </div>
  );
}
