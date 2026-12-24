import type { ReactNode } from "react";
import styles from "./panel.module.css";

/**
 * One subject: what it is, a sentence about it, and its controls. The
 * settings pages, shared links and the trash are all made of these.
 */
export function Panel({
  id,
  title,
  detail,
  children,
}: {
  id: string;
  title: string;
  detail?: ReactNode;
  children?: ReactNode;
}) {
  return (
    <section className={styles.panel} aria-labelledby={`${id}-heading`}>
      <div className={styles.words}>
        <h2 id={`${id}-heading`} className={styles.heading}>
          {title}
        </h2>
        {detail ? <p className={styles.detail}>{detail}</p> : null}
      </div>
      <div className={styles.body}>{children}</div>
    </section>
  );
}

/** Said in place of a page's contents for an account with no library. */
export function NoLibrary() {
  return <p className={styles.detail}>This account is not a member of any library.</p>;
}
