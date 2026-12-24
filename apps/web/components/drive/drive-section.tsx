"use client";

import { useCallback, useId, useState } from "react";
import { askFor, confirmThat } from "@/components/ui/ask";
import { Button } from "@/components/ui/button";
import { ErrorState, PendingState } from "@/components/ui/states";
import { toast } from "@/components/ui/toast";
import { Hidden } from "@/components/ui/visually-hidden";
import { connectDevice, disconnectDevice, fetchDevices } from "@/lib/api/endpoints";
import type { ApiProblem } from "@/lib/api/problem";
import type { ConnectedDevice } from "@/lib/api/types";
import { useAsyncData } from "@/lib/hooks/use-async-data";
import { formatDate } from "@/lib/format";
import formStyles from "@/components/ui/form.module.css";
import styles from "@/components/ui/rows.module.css";

/**
 * Opening the library as a network drive.
 *
 * Each device gets a password of its own, so the account's is never
 * stored in a drive mapping and a lost laptop can be cut off by itself.
 */
export function DriveSection({ userName }: { userName: string }) {
  const [busy, setBusy] = useState(false);
  const [created, setCreated] = useState<ConnectedDevice | null>(null);
  const [problem, setProblem] = useState<ApiProblem | null>(null);

  const load = useCallback((signal: AbortSignal) => fetchDevices({ signal }), []);
  const { state, reload } = useAsyncData<ConnectedDevice[]>(load);

  async function onConnect() {
    const name = await askFor({
      title: "Connect a device",
      label: "What is this device called?",
      initial: "My laptop",
      hint: "Only so that you can recognise it in this list.",
      action: "Connect",
    });
    if (!name) {
      return;
    }

    setBusy(true);
    setProblem(null);
    const result = await connectDevice(name);
    if (result.ok) {
      setCreated(result.data);
      await reload();
    } else {
      setProblem(result.problem);
    }
    setBusy(false);
  }

  async function onDisconnect(device: ConnectedDevice) {
    const sure = await confirmThat({
      title: `Disconnect “${device.name}”?`,
      detail: "The drive stops working there at once.",
      action: "Disconnect",
    });
    if (!sure) {
      return;
    }

    setBusy(true);
    setProblem(null);
    const result = await disconnectDevice(device.id);
    if (result.ok) {
      toast(`“${device.name}” was disconnected.`);
      setCreated((current) => (current?.id === device.id ? null : current));
      await reload();
    } else {
      setProblem(result.problem);
    }
    setBusy(false);
  }

  if (state.phase === "loading") {
    return <PendingState label="Loading devices…" />;
  }

  if (state.phase === "failed") {
    return (
      <ErrorState
        title="Devices could not be loaded"
        description={state.problem.detail}
        actionLabel="Try again"
        onAction={() => void reload({ showPending: true })}
      />
    );
  }

  return (
    <>
      {created?.password ? (
        <div role="group" aria-label={`How to connect ${created.name}`}>
          <p className={styles.meta}>
            In the file manager on “{created.name}”, add a network drive (WebDAV) with these. The
            password is shown only now.
          </p>
          <Copyable label="Address" value={`${window.location.origin}/dav/`} />
          <Copyable label="Name" value={userName} />
          <Copyable label="Password" value={created.password} />
          {window.location.protocol === "http:" ? (
            <p className={styles.meta}>
              Windows connects only to an address that starts with https.
            </p>
          ) : null}
        </div>
      ) : null}

      {state.data.length > 0 ? (
        <ul className={styles.list}>
          {state.data.map((device) => (
            <li key={device.id} className={styles.row}>
              <span className={styles.words}>
                <span className={styles.name}>{device.name}</span>
                <span className={styles.meta}>
                  {device.lastUsedAt
                    ? `last used ${formatDate(device.lastUsedAt)}`
                    : "not used yet"}
                </span>
              </span>
              <Button variant="quiet" onClick={() => void onDisconnect(device)} disabled={busy}>
                Disconnect<Hidden> {device.name}</Hidden>
              </Button>
            </li>
          ))}
        </ul>
      ) : null}

      <div className={styles.actions}>
        <Button onClick={() => void onConnect()} disabled={busy}>
          Connect a device
        </Button>
      </div>

      {problem ? <ErrorState title="That did not work" description={problem.detail} /> : null}
    </>
  );
}

/** A value to type or paste somewhere else. */
function Copyable({ label, value }: { label: string; value: string }) {
  const id = useId();
  const [copied, setCopied] = useState(false);

  async function onCopy() {
    try {
      await navigator.clipboard.writeText(value);
      setCopied(true);
    } catch {
      // Refused, or not offered over plain http. It is on screen and
      // selectable, so nothing is lost.
      setCopied(false);
    }
  }

  return (
    <>
      <label className={styles.name} htmlFor={id}>
        {label}
      </label>
      <div className={styles.linkRow}>
        <input
          id={id}
          className={formStyles.input}
          readOnly
          value={value}
          onFocus={(event) => event.target.select()}
        />
        <Button onClick={() => void onCopy()}>
          {copied ? "Copied" : "Copy"}
          <Hidden> {label.toLowerCase()}</Hidden>
        </Button>
      </div>
    </>
  );
}
