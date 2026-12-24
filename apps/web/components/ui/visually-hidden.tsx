import type { ReactNode } from "react";
import styles from "./visually-hidden.module.css";

/** Text for a screen reader that sighted people get from the layout. */
export function Hidden({ children }: { children: ReactNode }) {
  return <span className={styles.hidden}>{children}</span>;
}
