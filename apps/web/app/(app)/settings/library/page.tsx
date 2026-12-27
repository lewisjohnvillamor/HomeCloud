"use client";

import { DuplicateSection } from "@/components/files/duplicate-section";
import { HiddenMemoriesSection } from "@/components/memories/hidden-memories-section";
import { useActiveLibrary, useCanChange, useSeesAll } from "@/components/session/session-provider";
import { NoLibrary, Panel } from "@/components/settings/panel";
import { ScanSection } from "@/components/settings/scan-section";

export default function LibraryPage() {
  const library = useActiveLibrary();
  const canChange = useCanChange();
  const seesAll = useSeesAll();

  if (!library) {
    return (
      <Panel id="library" title="Library">
        <NoLibrary />
      </Panel>
    );
  }

  return (
    <>
      <Panel
        id="library"
        title={library.name}
        detail={
          library.rootPath ? (
            <>
              Kept in <code>{library.rootPath}</code> on the server.
            </>
          ) : seesAll ? null : (
            "You can see some of its folders. Its owner decides which."
          )
        }
      >
        {seesAll ? <ScanSection library={library.id} /> : null}
      </Panel>
      {canChange ? (
        <Panel
          id="duplicates"
          title="Duplicates"
          detail="Files that are exactly the same, wherever they are. Nothing is removed for you: the copies are listed and you decide."
        >
          <DuplicateSection library={library.id} />
        </Panel>
      ) : null}
      {seesAll ? (
        <Panel
          id="hidden-memories"
          title="Hidden memories"
          detail="Memories you hid from Home. The photos in them never went anywhere."
        >
          <HiddenMemoriesSection library={library.id} />
        </Panel>
      ) : null}
    </>
  );
}
