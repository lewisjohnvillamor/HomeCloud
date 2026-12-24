"use client";

import { useCallback, useEffect, useState } from "react";
import { useCanChange } from "@/components/session/session-provider";
import { Button } from "@/components/ui/button";
import { Icon } from "@/components/ui/icon";
import rows from "@/components/ui/rows.module.css";
import { ErrorState, PendingState } from "@/components/ui/states";
import { toast } from "@/components/ui/toast";
import { fetchScanStatus, startScan } from "@/lib/api/endpoints";
import type { ApiProblem } from "@/lib/api/problem";
import type { ScanStatus } from "@/lib/api/types";
import { useAsyncData } from "@/lib/hooks/use-async-data";

/** How often a running scan is re-checked. Slow enough to stay quiet. */
const SCAN_POLL_MS = 1500;

/** Finding what was put in the library's folder without HomeCloud. */
export function ScanSection({ library }: { library: string }) {
  const canChange = useCanChange();
  const [problem, setProblem] = useState<ApiProblem | null>(null);
  const load = useCallback(
    (signal: AbortSignal) => fetchScanStatus(library, { signal }),
    [library],
  );
  const { state, reload } = useAsyncData<ScanStatus>(load);
  const scan = state.phase === "ready" ? state.data : null;

  // Poll only while a scan is actually running, then stop. Nothing here
  // sets state directly; the reload does it from its own callback.
  useEffect(() => {
    if (!scan?.running) {
      return;
    }

    const timer = setInterval(() => void reload(), SCAN_POLL_MS);

    return () => clearInterval(timer);
  }, [scan?.running, reload]);

  async function onScan() {
    setProblem(null);
    const result = await startScan(library);

    if (result.ok) {
      toast("Scan started. It runs in the background.");
      await reload();
    } else {
      setProblem(result.problem);
    }
  }

  return (
    <>
      <p className={rows.meta}>
        If you put files in that folder yourself, scan to see them here. A scan never moves or
        deletes anything.
      </p>
      {state.phase === "loading" ? <PendingState label="Checking the last scan…" /> : null}
      {state.phase === "failed" ? (
        <ErrorState
          title="Scan status could not be loaded"
          description={state.problem.detail}
          actionLabel="Try again"
          onAction={() => void reload({ showPending: true })}
        />
      ) : null}
      {scan?.running ? <PendingState label="Scanning the library…" /> : null}
      {scan && !scan.running && scan.scanned !== null ? (
        <p className={rows.meta} role="status">
          Last scan indexed {scan.scanned} item{scan.scanned === 1 ? "" : "s"}
          {scan.missing ? `, and marked ${scan.missing} as missing` : ""}.
        </p>
      ) : null}
      {scan?.error ? <ErrorState title="The last scan failed" description={scan.error} /> : null}
      {problem ? <ErrorState title="That did not work" description={problem.detail} /> : null}
      {canChange ? (
        <Button onClick={() => void onScan()} disabled={scan?.running}>
          <Icon name="scan" />
          {scan?.running ? "Scanning…" : "Scan library"}
        </Button>
      ) : null}
    </>
  );
}
