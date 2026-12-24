"use client";

import { useEffect, useRef, useState, type CSSProperties } from "react";
import { Icon } from "@/components/ui/icon";
import { browse } from "@/lib/api/endpoints";
import type { Item } from "@/lib/api/types";
import styles from "./folder-tree.module.css";

type Folder = { name: string; path: string };
type Known = Readonly<Record<string, readonly Folder[]>>;

const BY_NAME = new Intl.Collator(undefined, { numeric: true, sensitivity: "base" });

function foldersIn(items: readonly Item[]): Folder[] {
  return items
    .filter((item) => item.kind === "folder")
    .map(({ name, path }) => ({ name, path }))
    .sort((a, b) => BY_NAME.compare(a.name, b.name));
}

/** The folder itself and every one above it, from the top. */
function wayTo(path: string): string[] {
  const parts = path === "" ? [] : path.split("/");
  return ["", ...parts.map((_, index) => parts.slice(0, index + 1).join("/"))];
}

/**
 * Where this folder is, and what is beside it.
 *
 * Only the way down to the open folder is unfolded. That keeps it short
 * enough to be a map in a library with thousands of folders, and means it
 * only ever reads folders the person has been through.
 */
export function FolderTree({
  library,
  path,
  listing,
  onNavigate,
}: {
  library: string;
  path: string;
  /** What is in the open folder, when that is known. */
  listing: readonly Item[] | null;
  onNavigate: (path: string) => void;
}) {
  const [read, setRead] = useState<Known>({});
  const asked = useRef(new Set<string>());
  // What the page has just loaded is newer than anything kept here.
  const known: Known = listing ? { ...read, [path]: foldersIn(listing) } : read;

  useEffect(() => {
    if (!listing) return;
    // Remembered for when somebody goes on into one of them.
    const timer = setTimeout(
      () => setRead((current) => ({ ...current, [path]: foldersIn(listing) })),
      0,
    );
    return () => clearTimeout(timer);
  }, [path, listing]);

  // Arriving part way down, by a link or a reload: the folders above were
  // never opened here, so they are read once.
  useEffect(() => {
    for (const above of wayTo(path).slice(0, -1)) {
      if (asked.current.has(above)) continue;
      asked.current.add(above);
      void browse(library, above).then((result) => {
        if (!result.ok) return;
        const folders = foldersIn(result.data.items);
        setRead((current) => ({ ...current, [above]: folders }));
      });
    }
  }, [library, path]);

  const open = new Set(wayTo(path));
  const rows: { folder: Folder; depth: number }[] = [];
  (function walk(parent: string, depth: number) {
    for (const folder of known[parent] ?? []) {
      rows.push({ folder, depth });
      if (open.has(folder.path)) walk(folder.path, depth + 1);
    }
  })("", 1);

  return (
    <nav className={styles.tree} aria-label="Folders">
      <ul className={styles.list}>
        {[{ folder: { name: "Files", path: "" }, depth: 0 }, ...rows].map(({ folder, depth }) => (
          <li key={folder.path}>
            <button
              type="button"
              className={styles.folder}
              style={{ "--depth": depth } as CSSProperties}
              aria-current={folder.path === path ? "true" : undefined}
              title={folder.name}
              onClick={() => onNavigate(folder.path)}
            >
              <Icon name={open.has(folder.path) ? "folder-open" : "folder"} />
              <span>{folder.name}</span>
            </button>
          </li>
        ))}
      </ul>
    </nav>
  );
}
