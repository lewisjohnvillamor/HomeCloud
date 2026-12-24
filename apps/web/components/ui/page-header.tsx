import type { ReactNode } from "react";
import styles from "./page-header.module.css";

/**
 * The top of every signed-in page: what this is, one line about it, and
 * what can be done here, always in the same place.
 */
export function PageHeader({
  title,
  lead,
  children,
}: {
  title: string;
  lead?: ReactNode;
  /** The page's main actions. */
  children?: ReactNode;
}) {
  return (
    <header className={styles.header}>
      <div className={styles.words}>
        <h1 className={styles.title}>{title}</h1>
        {lead ? <p className={styles.lead}>{lead}</p> : null}
      </div>
      {children ? <div className={styles.actions}>{children}</div> : null}
    </header>
  );
}
