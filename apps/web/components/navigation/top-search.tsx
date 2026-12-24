"use client";

import { usePathname, useRouter } from "next/navigation";
import { useEffect, useRef, type FormEvent } from "react";
import { Icon } from "@/components/ui/icon";
import { isCurrent } from "./navigation-items";
import styles from "./top-search.module.css";

/**
 * Search from anywhere. "/" jumps to it, as it does in most things with
 * a search box. The Search page has a box of its own, so it is left out
 * there, and on phones, where Search is one tap away in the bar.
 */
export function TopSearch() {
  const router = useRouter();
  const pathname = usePathname();
  const input = useRef<HTMLInputElement>(null);

  useEffect(() => {
    function onKeyDown(event: KeyboardEvent) {
      const target = event.target as HTMLElement | null;
      const typing = target?.closest("input, textarea, select, [contenteditable], [role=dialog]");
      if (event.key !== "/" || event.metaKey || event.ctrlKey || event.altKey || typing) return;
      if (!input.current?.offsetParent) return;
      event.preventDefault();
      input.current.focus();
    }

    document.addEventListener("keydown", onKeyDown);
    return () => document.removeEventListener("keydown", onKeyDown);
  }, []);

  if (isCurrent(pathname, "/search")) {
    return null;
  }

  function onSubmit(event: FormEvent) {
    event.preventDefault();
    const words = input.current?.value.trim();
    if (words) router.push(`/search?q=${encodeURIComponent(words)}`);
  }

  return (
    <div className={styles.bar}>
      <form className={styles.form} role="search" aria-label="Everywhere" onSubmit={onSubmit}>
        <Icon name="search" />
        <input
          ref={input}
          className={styles.input}
          type="search"
          aria-label="Search files and photos"
          placeholder="Search files and photos"
          autoComplete="off"
        />
        <kbd className={styles.key} aria-hidden="true">
          /
        </kbd>
      </form>
    </div>
  );
}
