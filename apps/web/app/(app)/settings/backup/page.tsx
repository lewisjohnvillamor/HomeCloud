"use client";

import { ServerBackupSection } from "@/components/backup/server-backup-section";
import { useServerOwner } from "@/components/session/session-provider";
import { Panel } from "@/components/settings/panel";
import rows from "@/components/ui/rows.module.css";

export default function ServerBackupPage() {
  const owner = useServerOwner();

  return (
    <Panel
      id="server-backup"
      title="Server backup"
      detail="Once a day, copies every file, account and album to another disk, and then tries the copy out."
    >
      {owner ? (
        <ServerBackupSection />
      ) : (
        <p className={rows.meta}>Only the owner of this server can see or change its backup.</p>
      )}
    </Panel>
  );
}
