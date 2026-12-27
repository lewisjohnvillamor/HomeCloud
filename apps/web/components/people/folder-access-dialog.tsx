"use client";

import { useState } from "react";
import { FolderPicker } from "@/components/files/folder-picker";
import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/dialog";
import formStyles from "@/components/ui/form.module.css";
import { Icon } from "@/components/ui/icon";
import rows from "@/components/ui/rows.module.css";
import { Hidden } from "@/components/ui/visually-hidden";
import type { FolderRef } from "@/lib/api/types";
import styles from "./folder-access-dialog.module.css";

/** Choosing between the whole library and some folders of it. */
export function FolderAccessDialog({
  library,
  who,
  initial,
  onSave,
  onClose,
}: {
  library: string;
  /** Null for someone who has not been invited yet. */
  who: string | null;
  /** Null for the whole library. */
  initial: FolderRef[] | null;
  onSave: (folders: FolderRef[] | null) => void;
  onClose: () => void;
}) {
  const [some, setSome] = useState(initial !== null);
  const [folders, setFolders] = useState<FolderRef[]>(initial ?? []);
  const [picking, setPicking] = useState(false);

  // One dialog at a time: the picker takes this one's place and gives it
  // back with the choice made so far.
  if (picking) {
    return (
      <FolderPicker
        library={library}
        title="Add a folder"
        action="Add this folder"
        from=""
        onChoose={(path, folder) => {
          if (folder && !folders.some((other) => other.id === folder.id)) {
            setFolders([...folders, { id: folder.id, path }]);
          }
          setPicking(false);
        }}
        onClose={() => setPicking(false)}
      />
    );
  }

  const seesLess =
    who !== null &&
    some &&
    (initial === null || initial.some((had) => !folders.some((kept) => kept.id === had.id)));

  return (
    <Dialog title={who ? `What ${who} can see` : "What they will see"} onClose={onClose}>
      <div role="radiogroup" aria-label="How much of the library">
        <label className={styles.choice}>
          <input type="radio" name="reach" checked={!some} onChange={() => setSome(false)} />
          The whole library
        </label>
        <label className={styles.choice}>
          <input type="radio" name="reach" checked={some} onChange={() => setSome(true)} />
          Only some folders
        </label>
      </div>

      {some ? (
        <div className={styles.some}>
          {folders.length > 0 ? (
            <ul className={rows.list}>
              {folders.map((folder) => (
                <li key={folder.id} className={rows.row}>
                  <span className={styles.path}>{folder.path}</span>
                  <Button
                    variant="quiet"
                    onClick={() => setFolders(folders.filter((other) => other.id !== folder.id))}
                  >
                    Remove<Hidden> {folder.path}</Hidden>
                  </Button>
                </li>
              ))}
            </ul>
          ) : null}
          <Button onClick={() => setPicking(true)}>
            <Icon name="folder" />
            Add a folder
          </Button>
          <p className={formStyles.hint}>
            They see everything in these folders, and the names of the folders these are in.
          </p>
        </div>
      ) : null}

      {seesLess ? (
        <p className={formStyles.hint}>
          {who} will see less than now, so links, upload links and televisions they set up stop
          working.
        </p>
      ) : null}

      <div className={styles.actions}>
        <Button onClick={onClose}>Cancel</Button>
        <Button
          variant="primary"
          disabled={some && folders.length === 0}
          onClick={() => onSave(some ? folders : null)}
        >
          Save
        </Button>
      </div>
    </Dialog>
  );
}
