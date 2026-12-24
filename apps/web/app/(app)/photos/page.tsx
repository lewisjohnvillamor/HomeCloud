"use client";

import { PhotosView } from "@/components/photos/photos-view";
import { useActiveLibrary } from "@/components/session/session-provider";
import { PageHeader } from "@/components/ui/page-header";
import { EmptyState } from "@/components/ui/states";

export default function PhotosPage() {
  const library = useActiveLibrary();

  if (!library) {
    return (
      <>
        <PageHeader title="Photos" />
        <EmptyState
          title="No library yet"
          description="This account is not a member of any library."
        />
      </>
    );
  }

  return <PhotosView library={library.id} />;
}
