"use client";

import Link from "next/link";
import { useCanChange, useSession } from "@/components/session/session-provider";
import { useSettingsSections } from "@/components/settings/sections";
import { Icon, type IconName } from "@/components/ui/icon";
import { PageHeader } from "@/components/ui/page-header";
import styles from "./more.module.css";

/**
 * What the bottom bar has no room for. On a wider screen the top bar
 * lists all of this, and nothing links here.
 */
export default function MorePage() {
  const { state, signOut } = useSession();
  const canChange = useCanChange();
  const settings = useSettingsSections();

  const library: { href: string; label: string; icon: IconName }[] = [
    { href: "/shared", label: "Shared links", icon: "link" },
    { href: "/trash", label: "Trash", icon: "trash" },
  ];
  if (canChange) {
    library.unshift({ href: "/backup", label: "Back up this phone", icon: "phone" });
  }

  return (
    <>
      <PageHeader
        title="More"
        lead={
          state.phase === "signed-in" && state.session.displayName
            ? `Signed in as ${state.session.displayName}`
            : undefined
        }
      />
      {[library, settings].map((links, index) => (
        <ul key={index} className={styles.list} aria-label={index === 0 ? "Library" : "Settings"}>
          {links.map((link) => (
            <li key={link.href}>
              <Link className={styles.link} href={link.href}>
                <Icon name={link.icon} />
                <span className={styles.label}>{link.label}</span>
                <Icon name="next" />
              </Link>
            </li>
          ))}
        </ul>
      ))}
      <ul className={styles.list}>
        <li>
          <button type="button" className={styles.link} onClick={() => void signOut()}>
            <Icon name="sign-out" />
            <span className={styles.label}>Sign out</span>
          </button>
        </li>
      </ul>
    </>
  );
}
