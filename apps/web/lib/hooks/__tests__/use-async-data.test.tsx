import { act, renderHook, waitFor } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import type { ApiResult } from "@/lib/api/client";
import { useAsyncData } from "@/lib/hooks/use-async-data";

// Stable per path, as a caller's useCallback would make it.
const loaders = new Map<string, () => Promise<ApiResult<string>>>();
function loader(path: string) {
  if (!loaders.has(path)) {
    loaders.set(path, async () => ({ ok: true, data: path }));
  }
  return loaders.get(path)!;
}

describe("useAsyncData", () => {
  it("reloads what the view shows now, even through a reload captured earlier", async () => {
    // An upload started in folder A holds the `reload` from that render.
    // When it finishes after the person has opened folder B, reloading
    // must load B, not bring A back under B's address.
    const { result, rerender } = renderHook(({ path }) => useAsyncData(loader(path)), {
      initialProps: { path: "A" },
    });
    await waitFor(() => expect(result.current.state).toEqual({ phase: "ready", data: "A" }));

    const reloadFromFolderA = result.current.reload;

    rerender({ path: "B" });
    await waitFor(() => expect(result.current.state).toEqual({ phase: "ready", data: "B" }));

    await act(() => reloadFromFolderA());

    expect(result.current.state).toEqual({ phase: "ready", data: "B" });
  });

  it("can show the pending state on a retry, so the button visibly does something", async () => {
    let resolve: (value: ApiResult<string>) => void = () => {};
    let calls = 0;
    const load = () => {
      calls += 1;
      return calls === 1
        ? Promise.resolve<ApiResult<string>>({
            ok: false,
            problem: { code: "dependency_unavailable", detail: "down" },
          })
        : new Promise<ApiResult<string>>((done) => {
            resolve = done;
          });
    };

    const { result } = renderHook(() => useAsyncData(load));
    await waitFor(() => expect(result.current.state.phase).toBe("failed"));

    let retry: Promise<void> = Promise.resolve();
    act(() => {
      retry = result.current.reload({ showPending: true });
    });
    expect(result.current.state.phase).toBe("loading");

    await act(async () => {
      resolve({ ok: true, data: "back" });
      await retry;
    });
    expect(result.current.state).toEqual({ phase: "ready", data: "back" });
  });
});
