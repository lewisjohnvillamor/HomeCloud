"use client";

import { useCallback, useState } from "react";
import { useActiveLibrary, useCanChange } from "@/components/session/session-provider";
import { confirmThat } from "@/components/ui/ask";
import { Button } from "@/components/ui/button";
import { ItemPicture } from "@/components/ui/item-picture";
import { PageHeader } from "@/components/ui/page-header";
import rows from "@/components/ui/rows.module.css";
import { EmptyState, ErrorState, PendingState } from "@/components/ui/states";
import { toast } from "@/components/ui/toast";
import { Hidden } from "@/components/ui/visually-hidden";
import type { ApiResult } from "@/lib/api/client";
import { deleteForever, fetchTrash, restoreItem } from "@/lib/api/endpoints";
import type { ApiProblem } from "@/lib/api/problem";
import type { Item } from "@/lib/api/types";
import { formatBytes, parentOf } from "@/lib/format";
import { useAsyncData } from "@/lib/hooks/use-async-data";

export default function TrashPage() {
  const library = useActiveLibrary();
  const canChange = useCanChange();
  const [problem, setProblem] = useState<ApiProblem | null>(null);
  const libraryId = library?.id;

  const load = useCallback(
    async (signal: AbortSignal): Promise<ApiResult<Item[]>> =>
      libraryId ? fetchTrash(libraryId, { signal }) : { ok: true, data: [] },
    [libraryId],
  );
  const { state, reload } = useAsyncData<Item[]>(load);

  async function onDeleteForever(item: Item) {
    const sure = await confirmThat({
      title: `Delete “${item.name}”${item.kind === "folder" ? " and everything in it" : ""} forever?`,
      detail:
        "It is removed from the disk with its earlier versions, and cannot be brought back.",
      action: "Delete forever",
      danger: true,
    });
    if (!sure) {
      return;
    }

    setProblem(null);
    const result = await deleteForever(item.id);

    if (result.ok) {
      toast(`“${item.name}” was deleted forever.`);
      await reload();
    } else {
      setProblem(result.problem);
    }
  }

  async function onRestore(item: Item) {
    setProblem(null);
    const result = await restoreItem(item.id);

    if (result.ok) {
      toast(`“${item.name}” restored.`);
      await reload();
    } else {
      setProblem(result.problem);
    }
  }

  return (
    <>
      <PageHeader
        title="Trash"
        lead="Deleted things stay here, taking up room, until you delete them forever."
      />

      {state.phase === "loading" ? <PendingState label="Loading the trash…" /> : null}
      {state.phase === "failed" ? (
        <ErrorState
          title="The trash could not be loaded"
          description={state.problem.detail}
          actionLabel="Try again"
          onAction={() => void reload({ showPending: true })}
        />
      ) : null}
      {problem ? <ErrorState title="That did not work" description={problem.detail} /> : null}

      {state.phase === "ready" && state.data.length === 0 ? (
        <EmptyState
          icon="trash"
          title="The trash is empty"
          description="Things you delete come here first, so a mistake can be put right."
        />
      ) : null}

      {state.phase === "ready" && state.data.length > 0 ? (
        <ul className={`${rows.list} ${rows.standing}`}>
          {state.data.map((item) => (
            <li key={item.id} className={rows.row}>
              <ItemPicture item={item} />
              <span className={rows.words}>
                <span className={rows.name}>{item.name}</span>
                <span className={rows.meta}>
                  {item.kind === "folder" ? "Folder" : formatBytes(item.sizeBytes)} · from{" "}
                  {parentOf(item.path) || "Files"}
                </span>
              </span>
              {canChange ? (
                <span className={rows.controls}>
                  <Button variant="quiet" onClick={() => void onRestore(item)}>
                    Restore<Hidden> {item.name}</Hidden>
                  </Button>
                  <Button variant="quiet" onClick={() => void onDeleteForever(item)}>
                    Delete forever<Hidden>: {item.name}</Hidden>
                  </Button>
                </span>
              ) : null}
            </li>
          ))}
        </ul>
      ) : null}
    </>
  );
}
