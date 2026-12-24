import type { ReactNode } from "react";
import { PrimaryNav } from "./navigation/primary-nav";
import { TopSearch } from "./navigation/top-search";
import styles from "./app-shell.module.css";

/**
 * The frame every page renders inside: a skip link, the primary
 * navigation, search, and one landmark `main` region.
 *
 * `nav` is false for someone who is not signed in: every destination in
 * it would only show them the sign-in form again.
 */
export function AppShell({
  children,
  nav = true,
  library,
}: {
  children: ReactNode;
  nav?: boolean;
  /** The name of the library being looked at. */
  library?: string | null;
}) {
  return (
    <div className={styles.shell} data-nav={nav}>
      <a className={styles.skipLink} href="#main-content">
        Skip to content
      </a>
      {nav ? <PrimaryNav library={library} /> : null}
      <div className={styles.column}>
        {nav ? <TopSearch /> : null}
        <main id="main-content" className={styles.main} tabIndex={-1}>
          <div className={styles.content}>{children}</div>
        </main>
      </div>
    </div>
  );
}
