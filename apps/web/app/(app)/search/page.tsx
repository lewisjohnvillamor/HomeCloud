"use client";

import { Suspense, useCallback, useEffect, useRef, useState, type FormEvent } from "react";
import Link from "next/link";
import { useRouter, useSearchParams } from "next/navigation";
import { Button, buttonStyles } from "@/components/ui/button";
import { Icon } from "@/components/ui/icon";
import { ItemPicture } from "@/components/ui/item-picture";
import { PageHeader } from "@/components/ui/page-header";
import { EmptyState, ErrorState, PendingState } from "@/components/ui/states";
import { Hidden } from "@/components/ui/visually-hidden";
import { Viewer } from "@/components/viewer/viewer";
import { useActiveLibrary } from "@/components/session/session-provider";
import {
  askLibrary,
  contentUrl,
  fetchAiSettings,
  searchLibrary,
} from "@/lib/api/endpoints";
import type { ApiProblem } from "@/lib/api/problem";
import type { AiSettings, SearchResult, Understood } from "@/lib/api/types";
import { snippetSegments } from "@/lib/api/types";
import { formatBytes, parentOf } from "@/lib/format";
import formStyles from "@/components/ui/form.module.css";
import segmented from "@/components/ui/segmented.module.css";
import styles from "./search.module.css";

type Mode = "search" | "ask";

type Results =
  | { phase: "idle" }
  | { phase: "searching" }
  | { phase: "done"; term: string; items: SearchResult[]; understood?: Understood }
  | { phase: "failed"; term: string; mode: Mode; problem: ApiProblem };

const KIND_LABEL: Record<Understood["kind"], string | null> = {
  any: null,
  photos: "Photos",
  videos: "Videos",
  documents: "Documents",
};

function formatDay(day: string): string {
  const parsed = new Date(`${day}T00:00:00Z`);
  return Number.isNaN(parsed.getTime())
    ? day
    : parsed.toLocaleDateString(undefined, {
        day: "numeric",
        month: "short",
        year: "numeric",
        timeZone: "UTC",
      });
}

/** What a question was understood as, in words, so a wrong reading shows. */
function describe(understood: Understood): string {
  const parts: string[] = [];
  const kind = KIND_LABEL[understood.kind];
  if (kind) parts.push(kind);
  if (understood.words) parts.push(`“${understood.words}”`);
  if (understood.from && understood.to) {
    parts.push(
      understood.from === understood.to
        ? `on ${formatDay(understood.from)}`
        : `${formatDay(understood.from)} – ${formatDay(understood.to)}`,
    );
  } else if (understood.from) {
    parts.push(`from ${formatDay(understood.from)}`);
  } else if (understood.to) {
    parts.push(`until ${formatDay(understood.to)}`);
  }
  return parts.join(" · ");
}

export default function SearchPage() {
  return (
    <>
      <PageHeader title="Search" />
      <Suspense fallback={<PendingState label="Loading search…" />}>
        <SearchFromAddress />
      </Suspense>
    </>
  );
}

/**
 * What was searched for lives in the address, so Back returns to the
 * results, a search can be bookmarked, and the box at the top of every
 * page only has to come here.
 */
function SearchFromAddress() {
  const params = useSearchParams();
  const words = params.get("q") ?? "";

  // A new address is a new search, box and all.
  return <Search key={words} words={words} />;
}

function Search({ words }: { words: string }) {
  const library = useActiveLibrary();
  const router = useRouter();
  const [viewing, setViewing] = useState<string | null>(null);
  const [term, setTerm] = useState(words);
  const [mode, setMode] = useState<Mode>("search");
  const [results, setResults] = useState<Results>({ phase: "idle" });

  // Whether asking is on decides only whether the Ask mode is offered.
  // If the settings cannot be read, plain search is still whole.
  const [settings, setSettings] = useState<AiSettings | null>(null);
  const libraryId = library?.id;
  useEffect(() => {
    if (!libraryId) return;
    const controller = new AbortController();
    void fetchAiSettings(libraryId, { signal: controller.signal }).then((result) => {
      if (!controller.signal.aborted) setSettings(result.ok ? result.data : null);
    });
    return () => controller.abort();
  }, [libraryId]);
  const canAsk = settings?.askRemote === true;
  const asking = canAsk && mode === "ask";

  // The search in flight. A new one aborts it, and a response that
  // arrives after it was replaced is dropped: a slow question asked
  // first otherwise landed last, under the words typed after it.
  const inFlight = useRef<AbortController | null>(null);
  useEffect(() => () => inFlight.current?.abort(), []);

  const run = useCallback(async (query: string, how: Mode) => {
    if (!libraryId) return;
    inFlight.current?.abort();
    const controller = new AbortController();
    inFlight.current = controller;
    setResults({ phase: "searching" });

    const next: Results = await (how === "ask"
      ? askLibrary(libraryId, query, { signal: controller.signal }).then(
          (result): Results =>
            result.ok
              ? {
                  phase: "done",
                  term: query,
                  items: result.data.results,
                  understood: result.data.understood,
                }
              : { phase: "failed", term: query, mode: how, problem: result.problem },
        )
      : searchLibrary(libraryId, query, { signal: controller.signal }).then(
          (result): Results =>
            result.ok
              ? { phase: "done", term: query, items: result.data }
              : { phase: "failed", term: query, mode: how, problem: result.problem },
        ));

    if (controller.signal.aborted) return;
    setResults(next);
  }, [libraryId]);

  useEffect(() => {
    if (!words) return;
    // After this render rather than during it: starting a search is a
    // change of state of its own.
    const timer = setTimeout(() => void run(words, "search"), 0);
    return () => clearTimeout(timer);
  }, [words, run]);

  async function submit(event: FormEvent) {
    event.preventDefault();
    const query = term.trim();
    if (!query) return;
    // A question stays out of the address and so out of the history.
    if (asking || query === words) await run(query, asking ? "ask" : "search");
    else router.replace(`/search?q=${encodeURIComponent(query)}`);
  }

  const files =
    results.phase === "done" ? results.items.filter((item) => item.kind === "file") : [];

  return (
    <>
      <form className={styles.form} onSubmit={submit} role="search">
        {canAsk ? (
          <div className={segmented.group} role="group" aria-label="How to search">
            <button
              type="button"
              className={segmented.option}
              aria-pressed={!asking ? "true" : "false"}
              onClick={() => setMode("search")}
            >
              Search
            </button>
            <button
              type="button"
              className={segmented.option}
              aria-pressed={asking ? "true" : "false"}
              onClick={() => setMode("ask")}
            >
              Ask
            </button>
          </div>
        ) : null}
        <div className={styles.row}>
          <input
            className={formStyles.input}
            aria-label={asking ? "Ask your library" : "Search your library"}
            // The page is this box; anyone who came here came to type.
            autoFocus={words === ""}
            type="search"
            value={term}
            maxLength={asking ? 300 : undefined}
            onChange={(event) => setTerm(event.target.value)}
            placeholder={asking ? "Photos of the dog last summer" : "Search files and photos"}
            autoComplete="off"
          />
          <Button type="submit" variant="primary" disabled={!library || term.trim() === ""}>
            <Icon name={asking ? "ai" : "search"} />
            {asking ? "Ask" : "Search"}
          </Button>
        </div>
        {asking && settings ? (
          <p className={formStyles.hint}>
            Your question, and only your question, is sent to{" "}
            {settings.remoteProvider ?? "the provider"} at {settings.remoteHost ?? "its address"}{" "}
            to be read. Nothing from your library is sent; the search runs here.
          </p>
        ) : results.phase === "idle" ? (
          <p className={formStyles.hint}>
            Looks through file names, the words inside documents and, if you turned it on under
            Private AI, what is in your photos.
          </p>
        ) : null}
      </form>

      {results.phase === "searching" ? (
        <PendingState label={asking ? "Asking…" : "Searching…"} />
      ) : null}

      {results.phase === "failed" ? (
        results.mode === "ask" ? (
          <ErrorState
            title="The question could not be answered"
            description={results.problem.detail}
            actionLabel="Search for these words instead"
            onAction={() => {
              setMode("search");
              void run(results.term, "search");
            }}
          />
        ) : (
          <ErrorState title="The search failed" description={results.problem.detail} />
        )
      ) : null}

      {results.phase === "done" && results.understood ? (
        <p className={styles.understood} role="status">
          <span className={styles.understoodLabel}>Understood as</span>{" "}
          {describe(results.understood)}
        </p>
      ) : null}

      {results.phase === "done" && results.items.length === 0 ? (
        <EmptyState
          icon="search"
          title="No matches"
          description={
            results.understood
              ? "Nothing in this library fits what the question was understood as. Try fewer details, or Search for a word in the name."
              : `Nothing in this library matches “${results.term}”.`
          }
        />
      ) : null}

      {results.phase === "done" && results.items.length > 0 ? (
        <ul className={styles.results}>
          {results.items.map((item) => (
            <li key={item.id} className={styles.result}>
              <ItemPicture item={item} />
              <div className={styles.resultBody}>
                {item.kind === "folder" ? (
                  <Link
                    className={styles.resultName}
                    href={`/files?path=${encodeURIComponent(item.path)}`}
                  >
                    {item.name}
                  </Link>
                ) : (
                  <button
                    type="button"
                    className={styles.resultName}
                    onClick={() => setViewing(item.id)}
                  >
                    {item.name}
                  </button>
                )}
                <span className={styles.resultMeta}>
                  {item.kind === "folder" ? "Folder" : formatBytes(item.sizeBytes)}
                  {parentOf(item.path) ? ` · in ${parentOf(item.path)}` : null}
                  {item.matched === "content" || item.matched === "name_and_content" ? (
                    <span className={styles.badge}>found in the document</span>
                  ) : null}
                </span>
                {item.objects.length > 0 ? (
                  // Said as what it is: the model's reading of the picture,
                  // not something the file says about itself.
                  <span className={styles.snippet}>
                    Recognised in the photo: {item.objects.join(", ")}
                  </span>
                ) : null}
                {item.snippet ? (
                  <span className={styles.snippet}>
                    {snippetSegments(item.snippet).map((segment, index) =>
                      segment.matched ? (
                        <mark key={index} className={styles.mark}>
                          {segment.text}
                        </mark>
                      ) : (
                        <span key={index}>{segment.text}</span>
                      ),
                    )}
                  </span>
                ) : null}
              </div>
              <span className={styles.resultActions}>
                <Link
                  className={`${buttonStyles.button} ${buttonStyles.quiet} ${styles.tool}`}
                  href={
                    parentOf(item.path)
                      ? `/files?path=${encodeURIComponent(parentOf(item.path))}`
                      : "/files"
                  }
                  title="Show in Files"
                >
                  <Icon name="files" />
                  <Hidden>Show in Files {item.name}</Hidden>
                </Link>
                {item.kind === "file" ? (
                  <a
                    className={`${buttonStyles.button} ${buttonStyles.quiet} ${styles.tool}`}
                    href={contentUrl(item.id)}
                    download={item.name}
                    title="Download"
                  >
                    <Icon name="download" />
                    <Hidden>Download {item.name}</Hidden>
                  </a>
                ) : null}
              </span>
            </li>
          ))}
        </ul>
      ) : null}

      {viewing ? (
        <Viewer
          items={files}
          open={viewing}
          onOpen={setViewing}
          onClose={() => setViewing(null)}
        />
      ) : null}
    </>
  );
}
