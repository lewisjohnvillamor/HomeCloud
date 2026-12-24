"use client";

import { useActiveLibrary, useCanChange } from "@/components/session/session-provider";
import { NoLibrary, Panel } from "@/components/settings/panel";
import { RequestSection } from "@/components/share/request-section";
import { SharedSection } from "@/components/share/shared-section";
import { PageHeader } from "@/components/ui/page-header";

export default function SharedPage() {
  const library = useActiveLibrary();
  const canChange = useCanChange();

  return (
    <>
      <PageHeader title="Shared links" lead="Everything people without an account can reach." />
      <Panel
        id="shares"
        title="Viewing links"
        detail="Whoever holds one of these can open that file, folder or album, and nothing else. Revoking a link takes effect at once."
      >
        {library ? <SharedSection library={library.id} /> : <NoLibrary />}
      </Panel>
      {canChange ? (
        <Panel
          id="upload-links"
          title="Upload links"
          detail="Whoever holds one of these can send files into the folder it names. They cannot see what is in it."
        >
          {library ? <RequestSection library={library.id} /> : <NoLibrary />}
        </Panel>
      ) : null}
    </>
  );
}
