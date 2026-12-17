"use client";

import { useCallback, useEffect, useRef, useState } from "react";
import type { ApiResult } from "@/lib/api/client";
import type { ApiProblem } from "@/lib/api/problem";

export type AsyncState<T> =
  | { phase: "loading" }
  | { phase: "ready"; data: T }
  | { phase: "failed"; problem: ApiProblem };

/**
 * Loads data for a view, with cancellation and a reload handle.
 *
 * One place owns this pattern so the abort handling, the "ignore a
 * response that arrived after the inputs changed" rule, and the lint
 * exemption for kicking off a fetch from an effect all live together
 * rather than being repeated in every component.
 */
export function useAsyncData<T>(
  load: (signal: AbortSignal) => Promise<ApiResult<T>>,
): {
  state: AsyncState<T>;
  reload: (options?: { showPending?: boolean }) => Promise<void>;
} {
  const [state, setState] = useState<AsyncState<T>>({ phase: "loading" });

  // Identifies the most recent request, so a slow earlier response
  // cannot overwrite a newer one.
  const generation = useRef(0);

  // The loader for what the view shows now. `reload` reads it from here
  // rather than closing over it: an upload or action that started in
  // folder A holds the `reload` from that render, and when it finishes
  // after the person has opened folder B it must reload B — reloading A
  // put A's listing under B's address.
  const latestLoad = useRef(load);
  useEffect(() => {
    latestLoad.current = load;
  }, [load]);

  // The reload in flight, so a second press of "Try again" replaces the
  // first instead of racing it.
  const reloading = useRef<AbortController | null>(null);

  const run = useCallback(
    async (
      fetch: (signal: AbortSignal) => Promise<ApiResult<T>>,
      signal: AbortSignal,
      showPending: boolean,
    ) => {
      generation.current += 1;
      const current = generation.current;

      if (showPending) {
        setState({ phase: "loading" });
      }

      const result = await fetch(signal);

      if (signal.aborted || current !== generation.current) {
        return;
      }

      setState(
        result.ok
          ? { phase: "ready", data: result.data }
          : { phase: "failed", problem: result.problem },
      );
    },
    [],
  );

  useEffect(() => {
    const controller = new AbortController();

    // This is the "subscribe to an external system" case: the fetch
    // starts here and state is set from its callback, never
    // synchronously during the effect body.
    // eslint-disable-next-line react-hooks/set-state-in-effect
    void run(load, controller.signal, false);

    return () => controller.abort();
  }, [load, run]);

  useEffect(() => () => reloading.current?.abort(), []);

  /** `showPending` for a retry after a failure, so the press is seen. */
  const reload = useCallback(
    async ({ showPending = false }: { showPending?: boolean } = {}) => {
      reloading.current?.abort();
      const controller = new AbortController();
      reloading.current = controller;
      await run(latestLoad.current, controller.signal, showPending);
    },
    [run],
  );

  return { state, reload };
}
