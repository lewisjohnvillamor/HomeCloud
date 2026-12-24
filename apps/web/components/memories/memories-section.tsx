"use client";

import { useCallback, useState } from "react";
import { useCanChange } from "@/components/session/session-provider";
import { Button } from "@/components/ui/button";
import { Icon } from "@/components/ui/icon";
import { EmptyState, ErrorState, PendingState } from "@/components/ui/states";
import { Hidden } from "@/components/ui/visually-hidden";
import { film } from "@/components/film/film";
import { PhotoTile } from "@/components/photos/photo-tile";
import { Viewer } from "@/components/viewer/viewer";
import { fetchMemories, hideMemory } from "@/lib/api/endpoints";
import type { ApiProblem } from "@/lib/api/problem";
import type { MemoryGroup } from "@/lib/api/types";
import { useAsyncData } from "@/lib/hooks/use-async-data";
import styles from "./memories.module.css";

/** About two full lines; opening one goes on through the rest. */
const SHOWN = 8;

/**
 * Memories on the home screen.
 *
 * Deterministic: what was taken on this day in earlier years, trips away
 * from home, and what arrived recently. No model is involved, which is
 * why this works with private AI switched off.
 *
 * Every memory can be dismissed. A memories engine that cannot be told
 * "not this one" eventually shows somebody a week they would rather not
 * be reminded of — and hiding hides the memory, never the photographs.
 */
export function MemoriesSection({ library }: { library: string }) {
  const canChange = useCanChange();
  const [problem, setProblem] = useState<ApiProblem | null>(null);
  const [busy, setBusy] = useState(false);
  const [viewing, setViewing] = useState<{ memory: string; item: string } | null>(null);

  const load = useCallback(
    (signal: AbortSignal) => fetchMemories(library, { signal }),
    [library],
  );
  const { state, reload } = useAsyncData<MemoryGroup[]>(load);

  async function onHide(memory: MemoryGroup) {
    setBusy(true);
    setProblem(null);

    const result = await hideMemory(library, memory.key);
    if (!result.ok) {
      setProblem(result.problem);
    }

    await reload();
    setBusy(false);
  }

  if (state.phase === "loading") {
    return <PendingState label="Loading memories…" />;
  }

  if (state.phase === "failed") {
    return (
      <ErrorState
        title="Memories could not be loaded"
        description={state.problem.detail}
        actionLabel="Try again"
        onAction={() => void reload({ showPending: true })}
      />
    );
  }

  if (state.data.length === 0) {
    return (
      <EmptyState
        title="No memories yet"
        description="Memories appear as photos build up — what you took on this day in other years, and trips away from home. You can bring back anything you have hidden under Settings, Library."
      />
    );
  }

  return (
    <>
      {problem ? <ErrorState title="That did not work" description={problem.detail} /> : null}

      {state.data.map((memory) => (
        <section key={memory.key} className={styles.memory} aria-labelledby={`m-${memory.key}`}>
          <div className={styles.header}>
            <h3 className={styles.title} id={`m-${memory.key}`}>
              {memory.title}
              <span className={styles.subtitle}>{memory.subtitle}</span>
            </h3>
            {canChange ? (
              <Button variant="quiet" disabled={busy} onClick={() => void onHide(memory)}>
                <Icon name="close" />
                Hide
                <Hidden>
                  {" "}
                  {memory.title} {memory.subtitle}
                </Hidden>
              </Button>
            ) : null}
          </div>

          <ul className={film.strip}>
            {memory.items.slice(0, SHOWN).map((item, index) => (
              <PhotoTile
                key={item.id}
                photo={item}
                number={index + 1}
                onOpen={(opened) => setViewing({ memory: memory.key, item: opened.id })}
              />
            ))}
          </ul>
        </section>
      ))}

      {viewing ? (
        <Viewer
          items={state.data.find((memory) => memory.key === viewing.memory)?.items ?? []}
          open={viewing.item}
          onOpen={(item) => setViewing({ ...viewing, item })}
          onClose={() => setViewing(null)}
        />
      ) : null}
    </>
  );
}
