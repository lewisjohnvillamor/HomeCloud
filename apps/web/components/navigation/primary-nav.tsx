"use client";

import Link from "next/link";
import { usePathname } from "next/navigation";
import { Icon } from "@/components/ui/icon";
import { Mark } from "@/components/ui/mark";
import { isCurrent, NAVIGATION_ITEMS } from "./navigation-items";
import styles from "./primary-nav.module.css";

/**
 * The application's only primary navigation. It is rendered once and
 * restyled per device class: a sidebar on wide viewports, a bottom bar on
 * narrow ones. Rendering two copies would duplicate the links for screen
 * reader and keyboard users.
 */
export function PrimaryNav({ library }: { library?: string | null }) {
  const pathname = usePathname();

  return (
    <div className={styles.frame}>
      <div className={styles.brand}>
        <Mark />
        <span className={styles.brandWords}>
          <span className={styles.brandName}>HomeCloud</span>
          {library ? <span className={styles.brandLibrary}>{library}</span> : null}
        </span>
      </div>

      <nav className={styles.nav} aria-label="Primary">
        <ul className={styles.list}>
          {NAVIGATION_ITEMS.map((item) => {
            const current = [item.href, ...(item.covers ?? [])].some((href) =>
              isCurrent(pathname, href),
            );

            return (
              <li
                key={item.href}
                className={styles.item}
                data-shown={item.shown}
                data-group={item.group}
              >
                <Link
                  href={item.href}
                  className={styles.link}
                  aria-current={current ? "page" : undefined}
                  data-current={current ? "true" : undefined}
                >
                  <Icon name={item.icon} />
                  {item.label}
                </Link>
              </li>
            );
          })}
        </ul>
      </nav>
    </div>
  );
}
