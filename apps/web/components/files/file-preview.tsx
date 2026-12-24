import type { ReactNode } from "react";
import { ItemPicture } from "@/components/ui/item-picture";
import type { Item } from "@/lib/api/types";
import { factsOf } from "@/lib/facts";
import styles from "./file-preview.module.css";

/** The file being looked at, beside the list it is in. */
export function FilePreview({ item, children }: { item: Item | null; children?: ReactNode }) {
  return (
    <aside className={styles.preview} aria-label="Preview">
      {item ? (
        <>
          <ItemPicture key={item.id} item={item} size="large" whole />
          <div className={styles.words}>
            <h2 className={styles.name}>{item.name}</h2>
            <dl className={styles.facts}>
              {factsOf(item).map(([name, value]) => (
                <div key={name}>
                  <dt>{name}</dt>
                  <dd>{value}</dd>
                </div>
              ))}
            </dl>
            <div className={styles.actions}>{children}</div>
          </div>
        </>
      ) : (
        <p className={styles.none}>Choose a file to see it here. Choose it again to open it.</p>
      )}
    </aside>
  );
}
