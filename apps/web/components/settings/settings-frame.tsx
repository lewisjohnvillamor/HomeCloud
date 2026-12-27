"use client";

import Link from "next/link";
import { usePathname } from "next/navigation";
import { useEffect, useRef, type ReactNode } from "react";
import { Icon } from "@/components/ui/icon";
import { PageHeader } from "@/components/ui/page-header";
import { useSettingsSections } from "./sections";
import styles from "./settings-frame.module.css";

/** Settings: one subject at a time, and a way to the others. */
export function SettingsFrame({ children }: { children: ReactNode }) {
  const pathname = usePathname();
  const sections = useSettingsSections();
  const nav = useRef<HTMLElement>(null);

  // On a phone the sections are a strip wider than the screen, and the
  // one being looked at could be past its edge.
  useEffect(() => {
    nav.current
      ?.querySelector("[aria-current]")
      ?.scrollIntoView({ block: "nearest", inline: "center" });
  }, [pathname]);

  return (
    <>
      <PageHeader title="Settings" />
      <div className={styles.frame}>
        <nav ref={nav} className={styles.nav} aria-label="Settings">
          <ul className={styles.list}>
            {sections.map((section) => (
              <li key={section.href}>
                <Link
                  className={styles.link}
                  href={section.href}
                  aria-current={pathname === section.href ? "page" : undefined}
                >
                  <Icon name={section.icon} />
                  {section.label}
                </Link>
              </li>
            ))}
          </ul>
        </nav>
        <div className={styles.section}>{children}</div>
      </div>
    </>
  );
}
