"use client";

import { BackupView } from "@/components/backup/backup-view";
import { useActiveLibrary, useCanManage, useSeesAll } from "@/components/session/session-provider";
import { PageHeader } from "@/components/ui/page-header";
import { EmptyState } from "@/components/ui/states";

export default function BackupPage() {
  const library = useActiveLibrary();
  const canManage = useCanManage();
  const seesAll = useSeesAll();

  return (
    <>
      <PageHeader title="Back up this phone" />
      {library && canManage ? (
        <BackupView library={library.id} />
      ) : library ? (
        <EmptyState
          title={
            seesAll
              ? "You can look at this library but not add to it"
              : "Phone backup needs the whole library"
          }
          description={
            seesAll
              ? "Ask its owner to let you change files, then come back here."
              : "It saves to a folder of its own, beside the ones you were given. You can still upload photos into your folders from Files."
          }
        />
      ) : (
        <EmptyState
          title="No library yet"
          description="This account is not a member of any library."
        />
      )}
    </>
  );
}
