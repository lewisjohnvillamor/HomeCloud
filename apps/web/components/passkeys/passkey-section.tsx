"use client";

import { useCallback, useState } from "react";
import { confirmThat } from "@/components/ui/ask";
import { Button } from "@/components/ui/button";
import { ErrorState, PendingState } from "@/components/ui/states";
import { toast } from "@/components/ui/toast";
import { Hidden } from "@/components/ui/visually-hidden";
import {
  fetchPasskeys,
  finishPasskeyRegistration,
  removePasskey,
  startPasskeyRegistration,
} from "@/lib/api/endpoints";
import type { ApiProblem } from "@/lib/api/problem";
import type { RegisteredPasskey } from "@/lib/api/types";
import { useAsyncData } from "@/lib/hooks/use-async-data";
import { createPasskey, isPasskeySupported } from "@/lib/webauthn";
import { formatDate } from "@/lib/format";
import styles from "@/components/ui/rows.module.css";

/**
 * Passkeys for the signed-in account.
 *
 * A passkey is an addition, not a replacement: the password still works,
 * so losing a device does not lock anyone out of their own server.
 */
export function PasskeySection() {
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<ApiProblem | null>(null);

  const load = useCallback((signal: AbortSignal) => fetchPasskeys({ signal }), []);
  const { state, reload } = useAsyncData<RegisteredPasskey[]>(load);

  async function onAdd() {
    setBusy(true);
    setProblem(null);

    const challenge = await startPasskeyRegistration();
    if (!challenge.ok) {
      setProblem(challenge.problem);
      setBusy(false);
      return;
    }

    try {
      const credential = await createPasskey(challenge.data.options);
      const nickname = deviceName();
      const registered = await finishPasskeyRegistration(
        challenge.data.ceremonyId,
        nickname,
        credential,
      );

      if (registered.ok) {
        toast(`Passkey “${nickname}” added.`);
        await reload();
      } else {
        setProblem(registered.problem);
      }
    } catch {
      // The person cancelled the browser prompt, or the authenticator
      // refused. Neither is a server error worth alarming them about.
      toast("No passkey was added.");
    }

    setBusy(false);
  }

  async function onRemove(passkey: RegisteredPasskey) {
    const confirmed = await confirmThat({
      title: `Remove “${passkey.nickname}”?`,
      detail: "You can still sign in with your password.",
      action: "Remove",
    });
    if (!confirmed) {
      return;
    }

    setBusy(true);
    const result = await removePasskey(passkey.id);

    if (result.ok) {
      toast(`Passkey “${passkey.nickname}” removed.`);
      await reload();
    } else {
      setProblem(result.problem);
    }

    setBusy(false);
  }

  if (!isPasskeySupported()) {
    return (
      <p className={styles.meta}>
        This browser cannot use passkeys. Your password still works.
      </p>
    );
  }

  if (state.phase === "loading") {
    return <PendingState label="Loading passkeys…" />;
  }

  if (state.phase === "failed") {
    return (
      <ErrorState
        title="Passkeys could not be loaded"
        description={state.problem.detail}
        actionLabel="Try again"
        onAction={() => void reload({ showPending: true })}
      />
    );
  }

  const passkeys = state.data;

  return (
    <>
      {passkeys.length > 0 ? (
        <ul className={styles.list}>
          {passkeys.map((passkey) => (
            <li key={passkey.id} className={styles.row}>
              <span className={styles.words}>
                <span className={styles.name}>{passkey.nickname}</span>
                <span className={styles.meta}>
                  Added {formatDate(passkey.createdAt)}
                  {passkey.lastUsedAt ? ` · last used ${formatDate(passkey.lastUsedAt)}` : ""}
                </span>
              </span>
              <Button variant="quiet" onClick={() => void onRemove(passkey)} disabled={busy}>
                Remove<Hidden> {passkey.nickname}</Hidden>
              </Button>
            </li>
          ))}
        </ul>
      ) : (
        <p className={styles.none}>No passkeys yet.</p>
      )}

      <div className={styles.actions}>
        <Button onClick={() => void onAdd()} disabled={busy}>
          Add a passkey
        </Button>
      </div>

      {problem ? <ErrorState title="That did not work" description={problem.detail} /> : null}
    </>
  );
}

/** A recognisable default name, so a list of passkeys is readable later. */
function deviceName(): string {
  const agent = navigator.userAgent;

  if (/iPhone|iPad/.test(agent)) return "iPhone or iPad";
  if (/Android/.test(agent)) return "Android device";
  if (/Macintosh/.test(agent)) return "Mac";
  if (/Windows/.test(agent)) return "Windows PC";
  if (/Linux/.test(agent)) return "Linux computer";

  return "This device";
}
