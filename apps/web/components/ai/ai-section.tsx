"use client";

import { useCallback, useState } from "react";
import { ErrorState, PendingState } from "@/components/ui/states";
import { fetchAiSettings, updateAiSettings } from "@/lib/api/endpoints";
import type { ApiProblem } from "@/lib/api/problem";
import type { AiSettings } from "@/lib/api/types";
import { useAsyncData } from "@/lib/hooks/use-async-data";
import styles from "./ai-section.module.css";

/**
 * The private AI switch.
 *
 * Two things are kept apart here, because conflating them is the failure
 * this feature has to avoid: what the owner asked for, and what this
 * machine can actually do. A server without the recogniser installed
 * says so, rather than accepting a setting and quietly doing nothing.
 *
 * Only what is built is offered. Face grouping exists in the setting the
 * server stores, but nothing implements it yet, so putting it on screen
 * would be a switch that lies.
 */
const CHOICES = [
  {
    profile: "off" as const,
    label: "Off",
    detail:
      "Nothing runs. Search still finds files by name and by the text inside documents, exactly as it does now.",
  },
  {
    profile: "text" as const,
    label: "Read text in pictures",
    detail:
      "Reads the words in scans, screenshots and photographs of documents, so you can search for what is written in them. Runs on the processor you already have — no graphics card, and nothing leaves this server.",
  },
  {
    profile: "photos" as const,
    label: "Also recognise what is in photos",
    detail:
      "Everything above, and looks at each photo for everyday things — people, dogs, cars, cake — so a search for “dog” finds pictures nobody named. Runs on the processor, a little at a time after each scan, so a first pass over a large library takes a while. Nothing leaves this server.",
  },
];

export function AiSection({ library, isOwner }: { library: string; isOwner: boolean }) {
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<ApiProblem | null>(null);

  const load = useCallback(
    (signal: AbortSignal) => fetchAiSettings(library, { signal }),
    [library],
  );
  const { state, reload } = useAsyncData<AiSettings>(load);

  async function onChoose(profile: AiSettings["profile"]) {
    await change({ profile });
  }

  async function change(update: { profile?: AiSettings["profile"]; ask_remote?: boolean }) {
    setBusy(true);
    setProblem(null);

    const result = await updateAiSettings(library, update);
    if (!result.ok) {
      setProblem(result.problem);
    }

    await reload();
    setBusy(false);
  }

  if (state.phase === "loading") {
    return <PendingState label="Loading AI settings…" />;
  }

  if (state.phase === "failed") {
    return (
      <ErrorState
        title="AI settings could not be loaded"
        description={state.problem.detail}
        actionLabel="Try again"
        onAction={() => void reload({ showPending: true })}
      />
    );
  }

  const settings = state.data;

  // Each choice needs its own piece of the machine. Photos is offered
  // when the model is there even without the text recogniser: recognising
  // what is in a photo is useful on its own, and the notice says what
  // is missing.
  function unavailable(profile: AiSettings["profile"]) {
    if (profile === "text") return !settings.ocrAvailable;
    if (profile === "photos") return !settings.objectsAvailable;
    return false;
  }

  return (
    <>
      {!settings.ocrAvailable ? (
        <p className={styles.notice}>
          This server cannot read text in pictures yet — the recogniser is not installed.
          Install <code className={styles.code}>tesseract-ocr</code> on the machine and
          restart HomeCloud. Everything else works without it.
        </p>
      ) : null}

      {!settings.objectsAvailable ? (
        <p className={styles.notice}>
          This server cannot recognise what is in photos yet — no object model is set up.
          The administrator sets <code className={styles.code}>HOMECLOUD_OBJECT_MODEL</code>{" "}
          and installs ONNX Runtime, then restarts HomeCloud. The README explains how.
        </p>
      ) : null}

      <ul className={styles.choices}>
        {CHOICES.map((choice) => {
          const chosen = settings.profile === choice.profile;

          return (
            <li key={choice.profile}>
              <button
                type="button"
                className={styles.choice}
                aria-pressed={chosen ? "true" : "false"}
                data-chosen={chosen ? "true" : undefined}
                disabled={busy || !isOwner || unavailable(choice.profile)}
                onClick={() => void onChoose(choice.profile)}
              >
                <span className={styles.choiceLabel}>{choice.label}</span>
                <span className={styles.choiceDetail}>{choice.detail}</span>
              </button>
            </li>
          );
        })}
      </ul>

      {settings.profile !== "off" && settings.pendingItems > 0 ? (
        <p className={styles.notice} role="status">
          {settings.pendingItems} {settings.pendingItems === 1 ? "picture" : "pictures"} still
          to read. They are read a hundred at a time after each scan, so this happens in the
          background and never holds up an upload.
        </p>
      ) : null}

      {settings.objectsAvailable && settings.objectsModel ? (
        <p className={styles.notice}>
          Recognising photos with <code className={styles.code}>{settings.objectsModel}</code>,
          on this server.
        </p>
      ) : null}

      {settings.objectsPending > 0 ? (
        <p className={styles.notice} role="status">
          {settings.objectsPending} {settings.objectsPending === 1 ? "photo" : "photos"} still
          to look at. Each scan spends up to ten minutes on them, newest first, using half the
          processor so uploads and previews stay quick.
        </p>
      ) : null}

      <RemoteAsking
        settings={settings}
        busy={busy}
        isOwner={isOwner}
        onChange={(askRemote) => void change({ ask_remote: askRemote })}
      />

      {!isOwner ? (
        <p className={styles.notice}>Only the library owner can change this.</p>
      ) : null}

      {problem ? <ErrorState title="That did not work" description={problem.detail} /> : null}

      <p className={styles.notice}>
        Grouping the people in your photos is still ahead. It will be its own choice here
        rather than arriving switched on.
      </p>
    </>
  );
}

/**
 * Asking with the owner's own key (ADR 0008).
 *
 * The one place a question leaves this server, so the choice names
 * exactly where it goes and exactly what goes: the question and today's
 * date, nothing from the library.
 */
function RemoteAsking({
  settings,
  busy,
  isOwner,
  onChange,
}: {
  settings: AiSettings;
  busy: boolean;
  isOwner: boolean;
  onChange: (askRemote: boolean) => void;
}) {
  if (!settings.remoteAvailable) {
    return (
      <p className={styles.notice}>
        Asking in plain language with your own AI key is not set up on this server. The
        administrator can add an Anthropic or OpenAI-compatible key; the README explains
        how. Search works fully without it.
      </p>
    );
  }

  const where = `${settings.remoteProvider ?? "the provider"} (${settings.remoteModel ?? "its model"}) at ${settings.remoteHost ?? "its address"}`;

  return (
    <section className={styles.remote} aria-labelledby="remote-asking-title">
      <h3 id="remote-asking-title" className={styles.remoteTitle}>
        Ask in plain language, with your own key
      </h3>
      <p className={styles.remoteDetail}>
        Lets anyone in this library type a question in Search, such as “photos of the dog
        last summer”. <strong>The question leaves this server:</strong> it is sent to{" "}
        {where}, with today’s date, and paid for by this server’s key. No file, file name,
        folder or photo is sent. The provider turns it into a search, which runs here.
        Their own terms decide how long they keep the question.
      </p>
      <button
        type="button"
        className={styles.choice}
        aria-pressed={settings.askRemote ? "true" : "false"}
        data-chosen={settings.askRemote ? "true" : undefined}
        disabled={busy || !isOwner}
        onClick={() => onChange(!settings.askRemote)}
      >
        <span className={styles.choiceLabel}>
          Send questions to {settings.remoteProvider ?? "the provider"}
        </span>
        <span className={styles.choiceDetail}>
          {settings.askRemote
            ? "On. Press again to stop. Nothing was kept from the questions, so there is nothing to delete."
            : "Off. Nothing is sent until this is pressed."}
        </span>
      </button>
    </section>
  );
}
