"use client";

import type { ReactNode } from "react";
import { AppShell } from "@/components/app-shell";
import { useActiveLibrary, useSession } from "./session-provider";

/**
 * The app frame, without navigation for someone the server says is not
 * signed in: every destination would only show the sign-in form again.
 *
 * Every other state keeps it. While loading, because nearly every load is
 * a signed-in person and hiding the bar would make the page jump; and
 * when the server cannot be reached, because the shell must stay usable
 * when a request fails (see e2e/shell.spec.ts).
 */
export function SessionShell({ children }: { children: ReactNode }) {
  const { state } = useSession();
  const library = useActiveLibrary();
  const nav = state.phase !== "anonymous";

  return (
    <AppShell nav={nav} library={library?.name}>
      {children}
    </AppShell>
  );
}
