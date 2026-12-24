"use client";

import { BackupView } from "@/components/backup/backup-view";
import { useActiveLibrary, useCanChange } from "@/components/session/session-provider";
import { PageHeader } from "@/components/ui/page-header";
import { EmptyState } from "@/components/ui/states";

export default function BackupPage() {
  const library = useActiveLibrary();
  const canChange = useCanChange();

  return (
    <>
      <PageHeader title="Back up this phone" />
      {library && canChange ? (
        <BackupView library={library.id} />
      ) : library ? (
        <EmptyState
          title="You can look at this library but not add to it"
          description="Ask its owner to let you change files, then come back here."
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
