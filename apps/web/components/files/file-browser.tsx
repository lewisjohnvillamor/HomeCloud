"use client";

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useCanChange, useSeesAll } from "@/components/session/session-provider";
import { Button, buttonStyles } from "@/components/ui/button";
import { ActionMenu, type MenuAction } from "@/components/ui/action-menu";
import { askFor } from "@/components/ui/ask";
import { Icon } from "@/components/ui/icon";
import { ItemPicture } from "@/components/ui/item-picture";
import { PageHeader } from "@/components/ui/page-header";
import { EmptyState, ErrorState, PendingState } from "@/components/ui/states";
import { toast } from "@/components/ui/toast";
import { Hidden } from "@/components/ui/visually-hidden";
import { FilePreview } from "@/components/files/file-preview";
import { FolderTree } from "@/components/files/folder-tree";
import { FolderPicker } from "@/components/files/folder-picker";
import { TransferTray, type Transfer } from "@/components/files/transfer-tray";
import { VersionDialog } from "@/components/files/version-dialog";
import { RequestDialog } from "@/components/share/request-dialog";
import { ShareDialog } from "@/components/share/share-dialog";
import { Viewer } from "@/components/viewer/viewer";
import segmented from "@/components/ui/segmented.module.css";
import {
  browse as browseRequest,
  contentUrl,
  copyItem,
  createFolder,
  moveItem,
  restoreItem,
  trashItem,
} from "@/lib/api/endpoints";
import { sendFile } from "@/lib/api/send-file";
import type { ApiProblem } from "@/lib/api/problem";
import type { Browse, Item } from "@/lib/api/types";
import { useAsyncData } from "@/lib/hooks/use-async-data";
import { useMedia } from "@/lib/hooks/use-media";
import { formatBytes, formatDate, joinPath, parentOf } from "@/lib/format";
import styles from "./file-browser.module.css";

export type FileBrowserProps = {
  library: string;
  /** Current folder path, "" for the library root. */
  path: string;
  /** Called when the user navigates; the page owns the URL. */
  onNavigate: (path: string) => void;
};

type SortKey = "name" | "size" | "modified";
type Sort = { key: SortKey; descending: boolean };
type Layout = "list" | "grid";

/** Room for the folders beside the files. */
const TWO_ACROSS = "(min-width: 64rem)";

/** Room for the folders, the files, and the one being looked at. */
const THREE_ACROSS = "(min-width: 90rem)";

const LAYOUT_KEY = "homecloud.files.layout";

const BY_NAME = new Intl.Collator(undefined, { numeric: true, sensitivity: "base" });

/** Folders first, whatever the order: they are where people go next. */
function sorted(items: readonly Item[], { key, descending }: Sort): Item[] {
  const direction = descending ? -1 : 1;

  return [...items].sort((a, b) => {
    if (a.kind !== b.kind) return a.kind === "folder" ? -1 : 1;
    const by =
      key === "size"
        ? a.sizeBytes - b.sizeBytes
        : key === "modified"
          ? (a.modifiedAt ?? "").localeCompare(b.modifiedAt ?? "")
          : 0;
    return (by || BY_NAME.compare(a.name, b.name)) * direction;
  });
}

/**
 * Whether a typed name is a name and not a path. "2024/May" would put the
 * item in another folder, or fail over one that does not exist.
 */
function isOneName(name: string): boolean {
  if (!name.includes("/")) return true;
  toast("A name cannot contain “/”. To put it in another folder, use Move to…", {
    failed: true,
  });
  return false;
}

function count(items: readonly Item[]): string {
  return items.length === 1 ? `“${items[0]?.name}”` : `${items.length} items`;
}

/**
 * The files in one folder: open, sort, pick several, and move or delete
 * them; drop files on it to upload.
 *
 * Everything here is a real button or link, so the whole view works from
 * the keyboard and reads correctly to a screen reader without any
 * bespoke focus management.
 */
export function FileBrowser({ library, path, onNavigate }: FileBrowserProps) {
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
  const [problem, setProblem] = useState<ApiProblem | null>(null);
  const uploadInput = useRef<HTMLInputElement>(null);
  const [viewing, setViewing] = useState<string | null>(null);
  // The file in the pane beside the list, where there is one.
  const beside = useMedia(THREE_ACROSS);
  const folders = useMedia(TWO_ACROSS);
  const [looking, setLooking] = useState<string | null>(null);
  const [placing, setPlacing] = useState<{ how: "move" | "copy"; items: Item[] } | null>(null);
  const [dropping, setDropping] = useState(false);
  const [sort, setSort] = useState<Sort>({ key: "name", descending: false });
  // Read once in the browser: this component is only ever rendered
  // there, after the session is known.
  const [layout, setLayout] = useState<Layout>(() =>
    typeof window !== "undefined" && window.localStorage?.getItem(LAYOUT_KEY) === "grid"
      ? "grid"
      : "list",
  );
  // Kept with the folder it belongs to, so going somewhere else starts
  // with nothing ticked.
  const [ticked, setTicked] = useState<{ path: string; ids: ReadonlySet<string> }>({
    path,
    ids: new Set(),
  });

  const load = useCallback(
    (signal: AbortSignal) => browseRequest(library, path, { signal }),
    [library, path],
  );
  const { state, reload } = useAsyncData<Browse>(load);
  // Someone with only some folders passes through others to reach them,
  // where there is nothing for them to change.
  const seesAll = useSeesAll();
  const mayChange = useCanChange();
  const canChange = mayChange && (state.phase === "ready" ? state.data.canChange : seesAll);
  const listed = state.phase === "ready" ? state.data.items : null;
  // For a moment after going into a folder, what is held is still what was
  // in the last one. The tree must not take that for what is in this one.
  const current =
    state.phase === "ready" && (state.data.folder?.path ?? "") === path ? listed : null;
  const items = useMemo(() => sorted(listed ?? [], sort), [listed, sort]);
  const files = useMemo(() => items.filter((item) => item.kind === "file"), [items]);
  const chosen = ticked.path === path ? items.filter((item) => ticked.ids.has(item.id)) : [];

  const shown = beside ? (files.find((item) => item.id === looking) ?? null) : null;

  /** Looks at it beside the list first, where there is room; then opens it. */
  function onOpen(item: Item) {
    if (beside && looking !== item.id) setLooking(item.id);
    else setViewing(item.id);
  }

  function tick(ids: Iterable<string>) {
    setTicked({ path, ids: new Set(ids) });
  }

  function onTick(item: Item) {
    const next = new Set(chosen.map((other) => other.id));
    if (!next.delete(item.id)) next.add(item.id);
    tick(next);
  }

  function onLayout(next: Layout) {
    setLayout(next);
    try {
      window.localStorage.setItem(LAYOUT_KEY, next);
    } catch {
      // Remembering it is a convenience; private windows may refuse.
    }
  }

  const run = useCallback(
    async (
      label: string,
      action: () => Promise<{ ok: boolean; problem?: ApiProblem }>,
    ) => {
      setBusy(label);
      setProblem(null);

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

  async function onUpload(given: Iterable<File> | null) {
    const chosen = Array.from(given ?? []);
    if (chosen.length === 0) {
      return;
    }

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

  // Files dragged anywhere over the page, not only over a target the size
  // of the list, which in an empty folder is nearly nothing.
  const drop = useRef<(files: File[]) => void>(() => {});
  const refusal = !mayChange
    ? "You can look at this library but not add to it."
    : !canChange
      ? "Open one of your folders to add files to it."
      : uploading
        ? "Wait for the current upload to finish, then drop these."
        : null;
  useEffect(() => {
    drop.current = (dropped) => void onUpload(dropped);
  });
  useEffect(() => {
    // Listening even when nothing can be taken: left alone, the browser
    // opens the dropped file in place of this page, which also ends the
    // upload that was running.
    const carriesFiles = (event: DragEvent) => event.dataTransfer?.types.includes("Files");

    function onDragOver(event: DragEvent) {
      if (!carriesFiles(event)) return;
      event.preventDefault();
      setDropping(refusal === null);
    }
    function onDragLeave(event: DragEvent) {
      // Leaving the window, rather than crossing between two elements.
      if (!event.relatedTarget) setDropping(false);
    }
    function onDrop(event: DragEvent) {
      if (!carriesFiles(event)) return;
      event.preventDefault();
      setDropping(false);
      if (refusal) {
        toast(refusal, { failed: true });
        return;
      }
      const entries = [...(event.dataTransfer?.items ?? [])];
      const given = [...(event.dataTransfer?.files ?? [])];
      // A folder arrives looking like a file nobody can read.
      const whole = given.filter((_, at) => !entries[at]?.webkitGetAsEntry?.()?.isDirectory);
      if (whole.length < given.length) {
        toast("Folders cannot be dropped here. Open the folder and drop the files in it.", {
          failed: true,
        });
      }
      if (whole.length > 0) drop.current(whole);
    }

    document.addEventListener("dragover", onDragOver);
    document.addEventListener("dragleave", onDragLeave);
    document.addEventListener("drop", onDrop);
    return () => {
      document.removeEventListener("dragover", onDragOver);
      document.removeEventListener("dragleave", onDragLeave);
      document.removeEventListener("drop", onDrop);
    };
  }, [refusal]);

  /**
   * Does the same thing to several items, one after another, and says
   * once how it went. Stops at the first refusal, which is usually the
   * answer for the rest too.
   */
  async function each(
    label: string,
    targets: readonly Item[],
    action: (item: Item) => Promise<{ ok: boolean; problem?: ApiProblem }>,
  ) {
    const done: Item[] = [];
    await run(label, async () => {
      for (const item of targets) {
        const result = await action(item);
        if (!result.ok) return result;
        done.push(item);
      }
      return { ok: true };
    });
    return done;
  }

  async function onPlace(folder: string) {
    if (!placing) return;
    const { how, items: targets } = placing;
    setPlacing(null);
    const send = how === "move" ? moveItem : copyItem;
    const done = await each(how === "move" ? "Moving" : "Copying", targets, (item) =>
      send(item.id, joinPath(folder, item.name)),
    );
    if (done.length === 0) return;
    tick([]);
    const where = folder === "" ? "Files" : `“${folder.split("/").at(-1)}”`;
    toast(`${how === "move" ? "Moved" : "Copied"} ${count(done)} to ${where}.`);
  }

  async function onNewFolder() {
    const name = await askFor({ title: "New folder", label: "Name", action: "Create folder" });
    if (!name || !isOneName(name)) {
      return;
    }

    const created = await run("Creating folder", () => createFolder(library, joinPath(path, name)));
    if (created) {
      toast(`Folder “${name}” created.`);
    }
  }

  async function onRename(item: Item) {
    const name = await askFor({
      title: `Rename “${item.name}”`,
      label: "New name",
      initial: item.name,
      action: "Rename",
    });
    if (!name || name === item.name || !isOneName(name)) {
      return;
    }

    const renamed = await run("Renaming", () =>
      moveItem(item.id, joinPath(parentOf(item.path), name)),
    );
    if (renamed) {
      toast(`Renamed to “${name}”.`);
    }
  }

  // Nothing is asked first: the trash keeps it, and Undo is quicker than
  // a question about something that was almost always meant.
  async function onTrash(targets: readonly Item[]) {
    const done = await each("Moving to trash", targets, (item) => trashItem(item.id));
    if (done.length === 0) return;
    tick([]);
    toast(`Moved ${count(done)} to the trash.`, {
      action: {
        label: "Undo",
        run: () => void each("Restoring", done, (item) => restoreItem(item.id)),
      },
    });
  }

  function rowActions(item: Item): MenuAction[] {
    const actions: MenuAction[] = [
      {
        key: "share",
        label: "Share",
        icon: "share",
        narrowOnly: true,
        onSelect: () => setSharing(item),
      },
      { key: "rename", label: "Rename", icon: "rename", onSelect: () => void onRename(item) },
      {
        key: "move",
        label: "Move to…",
        icon: "move",
        onSelect: () => setPlacing({ how: "move", items: [item] }),
      },
    ];
    if (item.kind === "file") {
      actions.push(
        {
          key: "copy",
          label: "Copy to…",
          icon: "copy",
          onSelect: () => setPlacing({ how: "copy", items: [item] }),
        },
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
    actions.push({
      key: "delete",
      label: "Delete",
      icon: "trash",
      danger: true,
      onSelect: () => void onTrash([item]),
    });
    return actions;
  }

  const crumbs = path === "" ? [] : path.split("/");
  const allTicked = items.length > 0 && chosen.length === items.length;

  /** The name, which opens the thing: a folder in place, a file over it. */
  function name(item: Item, picture: "small" | "large") {
    const inside = (
      <>
        <ItemPicture item={item} size={picture} />
        <span className={styles.nameWords}>
          <span className={styles.nameLabel}>{item.name}</span>
          {picture === "small" ? (
            // The columns say it to everyone else; this is their place
            // on a phone, which has no room for them.
            <span className={styles.under} aria-hidden="true">
              {item.kind === "folder"
                ? formatDate(item.modifiedAt)
                : `${formatBytes(item.sizeBytes)} · ${formatDate(item.modifiedAt)}`}
            </span>
          ) : null}
        </span>
      </>
    );

    return item.kind === "folder" ? (
      <button type="button" className={styles.name} onClick={() => onNavigate(item.path)}>
        {inside}
      </button>
    ) : (
      <button type="button" className={styles.name} onClick={() => onOpen(item)}>
        <Hidden>Open </Hidden>
        {inside}
      </button>
    );
  }

  function tickBox(item: Item) {
    return (
      <input
        type="checkbox"
        className={styles.tick}
        aria-label={`Select ${item.name}`}
        checked={ticked.path === path && ticked.ids.has(item.id)}
        onChange={() => onTick(item)}
      />
    );
  }

  function column(key: SortKey, label: string, className?: string) {
    const active = sort.key === key;
    return (
      <th
        scope="col"
        className={className}
        aria-sort={active ? (sort.descending ? "descending" : "ascending") : undefined}
      >
        <button
          type="button"
          className={styles.sort}
          onClick={() => setSort({ key, descending: active ? !sort.descending : key !== "name" })}
        >
          {label}
          {active ? <Icon name={sort.descending ? "down" : "up"} /> : null}
        </button>
      </th>
    );
  }

  return (
    <div className={styles.across}>
      <div className={styles.folders}>
        {folders ? (
          <FolderTree library={library} path={path} listing={current} onNavigate={onNavigate} />
        ) : null}
      </div>
      <div className={styles.here}>
        {crumbs.length > 0 ? (
          <nav className={styles.breadcrumb} aria-label="Folder path">
            <ol className={styles.breadcrumbList}>
              <li>
                <button type="button" className={styles.crumbButton} onClick={() => onNavigate("")}>
                  Files
                </button>
              </li>
              {crumbs.map((crumb, index) => (
                <li key={index}>
                  <Icon name="next" />
                  {index === crumbs.length - 1 ? (
                    <span className={styles.current} aria-current="page">
                      {crumb}
                    </span>
                  ) : (
                    <button
                      type="button"
                      className={styles.crumbButton}
                      onClick={() => onNavigate(crumbs.slice(0, index + 1).join("/"))}
                    >
                      {crumb}
                    </button>
                  )}
                </li>
              ))}
            </ol>
          </nav>
        ) : null}

        <PageHeader title={crumbs.at(-1) ?? "Files"}>
          {canChange ? (
            <>
              <Button onClick={() => void onNewFolder()} disabled={Boolean(busy)}>
                <Icon name="folder-new" />
                New folder
              </Button>
              <Button
                variant="primary"
                onClick={() => uploadInput.current?.click()}
                disabled={Boolean(busy) || uploading}
              >
                <Icon name="upload" />
                Upload files
              </Button>
              <input
                ref={uploadInput}
                className={styles.fileInput}
                type="file"
                multiple
                aria-label="Choose files to upload"
                // The visible button beside it opens this; as a tab stop of its own it
                // was an invisible one, where focus seemed to vanish for a key press.
                tabIndex={-1}
                onChange={(event) => void onUpload(event.target.files)}
              />
            </>
          ) : null}
        </PageHeader>

        <TransferTray transfers={transfers} onDismiss={() => setTransfers([])} />

        {problem ? <ErrorState title="That did not work" description={problem.detail} /> : null}

        {state.phase === "loading" ? <PendingState label="Loading files…" /> : null}
        {state.phase === "failed" ? (
          <ErrorState
            title="These files could not be loaded"
            description={state.problem.detail}
            actionLabel="Try again"
            onAction={() => void reload({ showPending: true })}
          />
        ) : null}

        {state.phase === "ready" && items.length === 0 ? (
          <EmptyState
            title={path === "" && !seesAll ? "No folders for you here" : "This folder is empty"}
            description={
              path === "" && !seesAll
                ? "The folders you were given are not here any more. Ask the library’s owner to choose them again."
                : canChange
                  ? "Drop files anywhere on this page, or choose Upload files."
                  : "Nothing has been added here yet."
            }
          />
        ) : null}

        {items.length > 0 ? (
          <>
            <div className={styles.bar} data-selecting={chosen.length > 0 ? "true" : undefined}>
              {chosen.length > 0 ? (
                <div className={styles.selection} role="group" aria-label="Selected items">
                  <Button variant="quiet" onClick={() => tick([])}>
                    <Icon name="close" />
                    <Hidden>Clear selection: </Hidden>
                    {chosen.length} selected
                  </Button>
                  <Button
                    variant="quiet"
                    disabled={Boolean(busy)}
                    onClick={() => setPlacing({ how: "move", items: chosen })}
                  >
                    <Icon name="move" />
                    Move
                  </Button>
                  <Button
                    variant="quiet"
                    disabled={Boolean(busy)}
                    onClick={() => void onTrash(chosen)}
                  >
                    <Icon name="trash" />
                    Delete
                  </Button>
                </div>
              ) : (
                <p className={styles.count}>
                  {busy ? `${busy}…` : `${items.length} item${items.length === 1 ? "" : "s"}`}
                </p>
              )}
              <div className={segmented.group} role="group" aria-label="Layout">
                {(["list", "grid"] as const).map((option) => (
                  <button
                    key={option}
                    type="button"
                    className={segmented.option}
                    aria-pressed={layout === option}
                    aria-label={option === "list" ? "List" : "Grid"}
                    title={option === "list" ? "List" : "Grid"}
                    onClick={() => onLayout(option)}
                  >
                    <Icon name={option} />
                  </button>
                ))}
              </div>
            </div>

            {layout === "grid" ? (
              <ul className={styles.grid}>
                {items.map((item) => (
                  <li
                    key={item.id}
                    className={styles.card}
                    data-ticked={chosen.includes(item) ? "true" : undefined}
                    data-looking={item === shown ? "true" : undefined}
                  >
                    {name(item, "large")}
                    {canChange ? (
                      <div className={styles.cardTools}>
                        {tickBox(item)}
                        <ActionMenu
                          name={item.name}
                          actions={rowActions(item).map((action) => ({
                            ...action,
                            narrowOnly: false,
                          }))}
                        />
                      </div>
                    ) : null}
                  </li>
                ))}
              </ul>
            ) : (
              <table className={styles.table}>
                <thead>
                  <tr>
                    {canChange ? (
                      <th scope="col" className={styles.tickCell}>
                        <input
                          type="checkbox"
                          className={styles.tick}
                          aria-label="Select everything"
                          checked={allTicked}
                          ref={(box) => {
                            if (box) box.indeterminate = chosen.length > 0 && !allTicked;
                          }}
                          onChange={() => tick(allTicked ? [] : items.map((item) => item.id))}
                        />
                      </th>
                    ) : null}
                    {column("name", "Name")}
                    {column("size", "Size", styles.hideNarrow)}
                    {column("modified", "Modified", styles.hideNarrow)}
                    <th scope="col">
                      <Hidden>Actions</Hidden>
                    </th>
                  </tr>
                </thead>
                <tbody>
                  {items.map((item) => (
                    <tr
                      key={item.id}
                      data-ticked={chosen.includes(item) ? "true" : undefined}
                      data-looking={item === shown ? "true" : undefined}
                    >
                      {canChange ? <td className={styles.tickCell}>{tickBox(item)}</td> : null}
                      <td className={styles.nameCell}>{name(item, "small")}</td>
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
                              className={`${buttonStyles.button} ${buttonStyles.quiet} ${styles.tool}`}
                              href={contentUrl(item.id)}
                              download={item.name}
                              title="Download"
                            >
                              <Icon name="download" />
                              <Hidden>Download {item.name}</Hidden>
                            </a>
                          ) : null}
                          {canChange ? (
                            <>
                              <Button
                                variant="quiet"
                                className={`${styles.tool} ${styles.wideOnly}`}
                                title="Share"
                                onClick={() => setSharing(item)}
                              >
                                <Icon name="share" />
                                <Hidden>Share {item.name}</Hidden>
                              </Button>
                              <ActionMenu name={item.name} actions={rowActions(item)} />
                            </>
                          ) : null}
                        </div>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            )}
          </>
        ) : null}

      </div>
      <div className={styles.beside}>
        <FilePreview item={shown}>
          {shown ? (
            <>
              <Button variant="primary" onClick={() => setViewing(shown.id)}>
                <Icon name="open" />
                Open
              </Button>
              <a
                className={`${buttonStyles.button} ${buttonStyles.quiet}`}
                href={contentUrl(shown.id)}
                download={shown.name}
              >
                <Icon name="download" />
                Download
              </a>
              {canChange ? (
                <>
                  <Button variant="quiet" onClick={() => setSharing(shown)}>
                    <Icon name="share" />
                    Share
                  </Button>
                  <Button
                    variant="quiet"
                    onClick={() => setPlacing({ how: "move", items: [shown] })}
                  >
                    <Icon name="move" />
                    Move
                  </Button>
                  <Button variant="quiet" onClick={() => void onTrash([shown])}>
                    <Icon name="trash" />
                    Delete
                  </Button>
                </>
              ) : null}
            </>
          ) : null}
        </FilePreview>
      </div>

      {dropping ? (
        <div className={styles.dropping}>
          <p>
            <Icon name="upload" />
            Drop to upload to {crumbs.at(-1) ?? "Files"}
          </p>
        </div>
      ) : null}

      {viewing ? (
        <Viewer
          items={files}
          open={viewing}
          onOpen={setViewing}
          onClose={() => setViewing(null)}
        />
      ) : null}
      {placing ? (
        <FolderPicker
          library={library}
          from={path}
          title={`${placing.how === "move" ? "Move" : "Copy"} ${count(placing.items)} to…`}
          action={placing.how === "move" ? "Move here" : "Copy here"}
          allowSame={placing.how === "copy"}
          unavailable={new Set(placing.items.map((item) => item.path))}
          onChoose={(folder) => void onPlace(folder)}
          onClose={() => setPlacing(null)}
        />
      ) : null}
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
      {sharing ? <ShareDialog item={sharing} onClose={() => setSharing(null)} /> : null}
    </div>
  );
}
