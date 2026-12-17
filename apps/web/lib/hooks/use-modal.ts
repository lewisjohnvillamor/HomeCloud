"use client";

import { useEffect, type RefObject } from "react";

const FOCUSABLE =
  'a[href], button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';

/**
 * What makes a panel a modal dialog to a keyboard: focus moves in, Tab
 * stays inside, Escape closes, and focus goes back to whatever opened it.
 *
 * Each dialog did the first and third on its own and none did the rest,
 * so Tab past the last control walked into the file table behind the
 * backdrop, and closing dropped focus on the page body, leaving a
 * keyboard user to start again from the top.
 */
export function useModal(
  panel: RefObject<HTMLElement | null>,
  initialFocus: RefObject<HTMLElement | null>,
  onClose: () => void,
) {
  useEffect(() => {
    const opener = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    initialFocus.current?.focus();

    return () => {
      // Only if it is still in the page: a row that opened the dialog
      // may have been removed by what the dialog did.
      if (opener?.isConnected) {
        opener.focus();
      }
    };
  }, [initialFocus]);

  useEffect(() => {
    function onKeyDown(event: KeyboardEvent) {
      if (event.key === "Escape") {
        onClose();
        return;
      }
      if (event.key !== "Tab" || !panel.current) {
        return;
      }

      const focusable = Array.from(panel.current.querySelectorAll<HTMLElement>(FOCUSABLE));
      const first = focusable[0];
      const last = focusable.at(-1);
      if (!first || !last) {
        return;
      }

      const active = document.activeElement;
      const outside = !panel.current.contains(active);
      if (event.shiftKey && (active === first || outside)) {
        event.preventDefault();
        last.focus();
      } else if (!event.shiftKey && (active === last || outside)) {
        event.preventDefault();
        first.focus();
      }
    }

    document.addEventListener("keydown", onKeyDown);
    return () => document.removeEventListener("keydown", onKeyDown);
  }, [panel, onClose]);
}
