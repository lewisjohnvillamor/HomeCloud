import type { ReactNode } from "react";
import { AskHost } from "@/components/ui/ask";
import { ToastHost } from "@/components/ui/toast";
import { AuthGate } from "@/components/session/auth-gate";
import { SessionProvider } from "@/components/session/session-provider";
import { SessionShell } from "@/components/session/session-shell";

/** The signed-in product: navigation, session, and the pages behind it. */
export default function AppLayout({ children }: { children: ReactNode }) {
  return (
    <SessionProvider>
      <SessionShell>
        {/* Presentation only: the server enforces access on every request. */}
        <AuthGate>{children}</AuthGate>
      </SessionShell>
      <AskHost />
      <ToastHost />
    </SessionProvider>
  );
}
