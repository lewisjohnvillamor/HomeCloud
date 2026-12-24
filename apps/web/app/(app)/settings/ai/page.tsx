"use client";

import { AiSection } from "@/components/ai/ai-section";
import { useActiveLibrary } from "@/components/session/session-provider";
import { NoLibrary, Panel } from "@/components/settings/panel";

export default function AiPage() {
  const library = useActiveLibrary();

  return (
    <Panel
      id="ai"
      title="Private AI"
      detail="Off unless you turn it on. Everything runs on this machine — nothing is sent anywhere, and no account is needed."
    >
      {library ? (
        <AiSection library={library.id} isOwner={library.role === "owner"} />
      ) : (
        <NoLibrary />
      )}
    </Panel>
  );
}
