"use client";

import { useCallback, useState } from "react";
import { useCanChange } from "@/components/session/session-provider";
import { Button } from "@/components/ui/button";
import rows from "@/components/ui/rows.module.css";
import { ErrorState, PendingState } from "@/components/ui/states";
import { toast } from "@/components/ui/toast";
import { Hidden } from "@/components/ui/visually-hidden";
import { fetchSharesForLibrary, revokeShare } from "@/lib/api/endpoints";
import type { ApiProblem } from "@/lib/api/problem";
import type { Share } from "@/lib/api/types";
import { formatDate } from "@/lib/format";
import { useAsyncData } from "@/lib/hooks/use-async-data";

/** Live links to things in this library, and switching them off. */
export function SharedSection({ library }: { library: string }) {
  const canChange = useCanChange();
  const [problem, setProblem] = useState<ApiProblem | null>(null);
  const load = useCallback(
    (signal: AbortSignal) => fetchSharesForLibrary(library, { signal }),
    [library],
  );
  const { state, reload } = useAsyncData<Share[]>(load);

  async function onRevoke(share: Share) {
    setProblem(null);
    const result = await revokeShare(share.id);

    if (result.ok) {
      toast(`The link to “${share.itemName}” was revoked.`);
      await reload();
    } else {
      setProblem(result.problem);
    }
  }

  if (state.phase === "loading") {
    return <PendingState label="Loading links…" />;
  }
  if (state.phase === "failed") {
    return (
      <ErrorState
        title="Links could not be loaded"
        description={state.problem.detail}
        actionLabel="Try again"
        onAction={() => void reload({ showPending: true })}
      />
    );
  }

  return (
    <>
      {problem ? <ErrorState title="That did not work" description={problem.detail} /> : null}
      {state.data.length === 0 ? (
        <p className={rows.none}>
          Nothing is shared. To share something, choose Share beside it in Files, or open an album.
        </p>
      ) : (
        <ul className={rows.list}>
          {state.data.map((share) => (
            <li key={share.id} className={rows.row}>
              <span className={rows.words}>
                <span className={rows.name}>{share.itemName}</span>
                <span className={rows.meta}>
                  {share.expiresAt ? `Expires ${formatDate(share.expiresAt)}` : "No expiry"} ·
                  opened {share.accessCount} time{share.accessCount === 1 ? "" : "s"}
                  {share.protected ? " · password required" : ""}
                </span>
              </span>
              {canChange ? (
                <Button variant="quiet" onClick={() => void onRevoke(share)}>
                  Revoke<Hidden> the link to {share.itemName}</Hidden>
                </Button>
              ) : null}
            </li>
          ))}
        </ul>
      )}
    </>
  );
}
