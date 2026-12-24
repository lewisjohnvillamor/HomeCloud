"use client";

import { useEffect, useId, useRef, useState, type FormEvent } from "react";
import Link from "next/link";
import { Button, buttonStyles } from "@/components/ui/button";
import { Icon } from "@/components/ui/icon";
import { EmptyState, ErrorState, PendingState } from "@/components/ui/states";
import { useActiveLibrary } from "@/components/session/session-provider";
import {
  askLibrary,
  contentUrl,
  fetchAiSettings,
  searchLibrary,
  thumbnailUrl,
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
  const library = useActiveLibrary();
  const inputId = useId();
  const [term, setTerm] = useState("");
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

  async function run(query: string, how: Mode) {
    if (!library) return;
    inFlight.current?.abort();
    const controller = new AbortController();
    inFlight.current = controller;
    setResults({ phase: "searching" });

    const next: Results = await (how === "ask"
      ? askLibrary(library.id, query, { signal: controller.signal }).then(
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
      : searchLibrary(library.id, query, { signal: controller.signal }).then(
          (result): Results =>
            result.ok
              ? { phase: "done", term: query, items: result.data }
              : { phase: "failed", term: query, mode: how, problem: result.problem },
        ));

    if (controller.signal.aborted) return;
    setResults(next);
  }

  async function submit(event: FormEvent) {
    event.preventDefault();
    const query = term.trim();
    if (!query) return;
    await run(query, asking ? "ask" : "search");
  }

  return (
    <>
      <h1>Search</h1>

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
        <label className={formStyles.label} htmlFor={inputId}>
          {asking ? "Ask your library" : "Search your library"}
        </label>
        <div className={styles.row}>
          <input
            id={inputId}
            className={formStyles.input}
            type="search"
            value={term}
            maxLength={asking ? 300 : undefined}
            onChange={(event) => setTerm(event.target.value)}
            placeholder={asking ? "Photos of the dog last summer" : "File or folder name"}
            autoComplete="off"
          />
          <Button type="submit" variant="primary" disabled={!library || term.trim() === ""}>
            {asking ? "Ask" : "Search"}
          </Button>
        </div>
        {asking && settings ? (
          <p className={formStyles.hint}>
            Your question, and only your question, is sent to{" "}
            {settings.remoteProvider ?? "the provider"} at {settings.remoteHost ?? "its address"}{" "}
            to be read. Nothing from your library is sent; the search runs here.
          </p>
        ) : (
          <p className={formStyles.hint}>
            Searches file names, the text inside documents and, when photo understanding is
            on, what is in your photos. Run a scan from More after adding files.
          </p>
        )}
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
              {item.isImage || item.isVideo ? (
                // A photo found by what is in it is easiest to confirm by
                // looking at it. Decorative: the name beside it is the label.
                // The optimizer cannot reach a private, session-protected
                // origin.
                // eslint-disable-next-line @next/next/no-img-element
                <img
                  className={styles.thumbnail}
                  src={thumbnailUrl(item.id, "small")}
                  alt=""
                  loading="lazy"
                  decoding="async"
                />
              ) : (
                <span className={styles.kindIcon}>
                  <Icon name={item.kind === "folder" ? "folder" : "file"} />
                </span>
              )}
              <div className={styles.resultBody}>
                <span className={styles.resultName}>{item.name}</span>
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
                <span className={styles.resultActions}>
                  <Link
                    className={`${buttonStyles.button} ${buttonStyles.quiet}`}
                    href={
                      item.kind === "folder"
                        ? `/files?path=${encodeURIComponent(item.path)}`
                        : `/files?path=${encodeURIComponent(parentOf(item.path))}`
                    }
                  >
                    <Icon name="files" />
                    Show in Files
                    <span className={styles.visuallyHidden}> {item.name}</span>
                  </Link>
                  {item.kind === "file" ? (
                    <a
                      className={`${buttonStyles.button} ${buttonStyles.quiet}`}
                      href={contentUrl(item.id)}
                      download={item.name}
                    >
                      <Icon name="download" />
                      Download
                      <span className={styles.visuallyHidden}> {item.name}</span>
                    </a>
                  ) : null}
                </span>
              </div>
            </li>
          ))}
        </ul>
      ) : null}
    </>
  );
}
