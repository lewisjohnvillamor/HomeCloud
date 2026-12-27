"use client";

import { useCallback, useState } from "react";
import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/dialog";
import { Icon } from "@/components/ui/icon";
import { ErrorState, PendingState } from "@/components/ui/states";
import { browse } from "@/lib/api/endpoints";
import type { Browse, Item } from "@/lib/api/types";
import { parentOf } from "@/lib/format";
import { useAsyncData } from "@/lib/hooks/use-async-data";
import styles from "./folder-picker.module.css";

/**
 * Choosing where something goes by walking there, rather than by typing
 * a path from memory.
 */
export function FolderPicker({
  library,
  title,
  action,
  from,
  unavailable,
  allowSame = false,
  onChoose,
  onClose,
}: {
  library: string;
  title: string;
  /** The verb on the button: "Move here". */
  action: string;
  /** The folder it opens in, which is where the things are now. */
  from: string;
  /** Folders being moved, which cannot go inside themselves. */
  unavailable?: ReadonlySet<string>;
  /** Whether the folder they are already in is an answer. */
  allowSame?: boolean;
  /** The folder is null at the top of the library. */
  onChoose: (path: string, folder: Item | null) => void;
  onClose: () => void;
}) {
  const [path, setPath] = useState(from);
  const load = useCallback(
    (signal: AbortSignal) => browse(library, path, { signal }),
    [library, path],
  );
  const { state } = useAsyncData<Browse>(load);
  const folders =
    state.phase === "ready"
      ? state.data.items.filter((item) => item.kind === "folder" && !unavailable?.has(item.path))
      : [];
  const here = path === "" ? "Files" : (path.split("/").at(-1) ?? path);

  return (
    <Dialog title={title} onClose={onClose}>
      <div className={styles.here}>
        {path === "" ? null : (
          <Button variant="quiet" className={styles.up} onClick={() => setPath(parentOf(path))}>
            <Icon name="back" />
            Back
          </Button>
        )}
        <strong className={styles.name}>{here}</strong>
      </div>

      <div className={styles.list}>
        {state.phase === "loading" ? <PendingState label="Loading folders…" /> : null}
        {state.phase === "failed" ? (
          <ErrorState title="These folders could not be loaded" description={state.problem.detail} />
        ) : null}
        {state.phase === "ready" && folders.length === 0 ? (
          <p className={styles.empty}>No folders in here.</p>
        ) : null}
        {folders.map((folder) => (
          <button
            key={folder.id}
            type="button"
            className={styles.folder}
            onClick={() => setPath(folder.path)}
          >
            <Icon name="folder" />
            <span className={styles.name}>{folder.name}</span>
            <Icon name="next" />
          </button>
        ))}
      </div>

      <div className={styles.actions}>
        <Button onClick={onClose}>Cancel</Button>
        <Button
          variant="primary"
          disabled={
            state.phase !== "ready" || !state.data.canChange || (!allowSame && path === from)
          }
          onClick={() => onChoose(path, state.phase === "ready" ? state.data.folder : null)}
        >
          {action}
        </Button>
      </div>
    </Dialog>
  );
}
