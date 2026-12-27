"use client";

import { useCallback, useState } from "react";
import { FolderAccessDialog } from "@/components/people/folder-access-dialog";
import { askFor, confirmThat } from "@/components/ui/ask";
import { Button } from "@/components/ui/button";
import { ErrorState, PendingState } from "@/components/ui/states";
import { Hidden } from "@/components/ui/visually-hidden";
import {
  createInvitation,
  fetchInvitations,
  fetchMembers,
  removeMember,
  revokeInvitation,
  updateMember,
  updateMemberFolders,
} from "@/lib/api/endpoints";
import type { ApiResult } from "@/lib/api/client";
import type { ApiProblem } from "@/lib/api/problem";
import type { FolderRef, Invitation, Member } from "@/lib/api/types";
import { useAsyncData } from "@/lib/hooks/use-async-data";
import { formatBytes, formatDate } from "@/lib/format";
import formStyles from "@/components/ui/form.module.css";
import styles from "@/components/ui/rows.module.css";

/** How long a new invitation lasts, in days. */
const INVITATION_DAYS = 7;

const GIGABYTE = 1024 ** 3;

const ROLE_LABELS = { owner: "Owner", member: "Can change files", viewer: "Can only look" };

type People = { members: Member[]; invitations: Invitation[] };

/**
 * Who can reach this library.
 *
 * Members see the list — sharing a library with someone you cannot name
 * is not sharing — but only the owner sees the invite and remove
 * controls, and the server refuses them for anyone else regardless.
 */
export function PeopleSection({ library, isOwner }: { library: string; isOwner: boolean }) {
  const [inviteRole, setInviteRole] = useState<"member" | "viewer">("member");
  const [inviteFolders, setInviteFolders] = useState<FolderRef[] | null>(null);
  // Whose folders are being chosen: a member's, or those of the next invitation.
  const [choosing, setChoosing] = useState<Member | "invitation" | null>(null);
  const [link, setLink] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<ApiProblem | null>(null);

  const load = useCallback(
    async (signal: AbortSignal): Promise<ApiResult<People>> => {
      const members = await fetchMembers(library, { signal });
      if (!members.ok) {
        return members;
      }

      // Only the owner may list invitations; for a member the section
      // simply shows the people, with no pending list.
      if (!isOwner) {
        return { ok: true, data: { members: members.data, invitations: [] } };
      }

      const invitations = await fetchInvitations(library, { signal });
      if (!invitations.ok) {
        return invitations;
      }

      return { ok: true, data: { members: members.data, invitations: invitations.data } };
    },
    [library, isOwner],
  );

  const { state, reload } = useAsyncData<People>(load);

  async function onInvite() {
    setBusy(true);
    setProblem(null);
    setCopied(false);

    const result = await createInvitation(library, INVITATION_DAYS, inviteRole, idsOf(inviteFolders));

    if (result.ok && result.data.token) {
      setLink(`${window.location.origin}/invite/${result.data.token}`);
      await reload();
    } else if (!result.ok) {
      setProblem(result.problem);
    }

    setBusy(false);
  }

  async function onRevoke(invitation: Invitation) {
    setBusy(true);
    const result = await revokeInvitation(invitation.id);

    if (!result.ok) {
      setProblem(result.problem);
    }

    setLink(null);
    await reload();
    setBusy(false);
  }

  async function onUpdate(
    member: Member,
    change: { role?: "member" | "viewer"; storageLimitBytes?: number | null },
  ) {
    setBusy(true);
    setProblem(null);
    const result = await updateMember(library, member.userId, {
      role: member.role === "viewer" ? "viewer" : "member",
      storageLimitBytes: member.storageLimitBytes,
      ...change,
    });
    if (!result.ok) {
      setProblem(result.problem);
    }
    await reload();
    setBusy(false);
  }

  async function onRole(member: Member, role: "member" | "viewer") {
    if (
      role === "viewer" &&
      !(await confirmThat({
        title: `Let ${member.displayName} only look?`,
        detail: "Links they have shared stop working. Files they added stay.",
        action: "Only look",
      }))
    ) {
      return;
    }
    void onUpdate(member, { role });
  }

  async function onFolders(folders: FolderRef[] | null) {
    const who = choosing;
    setChoosing(null);
    if (who === "invitation") {
      setInviteFolders(folders);
      // The link on screen opens what was chosen before.
      setLink(null);
      return;
    }
    if (!who) {
      return;
    }
    setBusy(true);
    setProblem(null);
    const result = await updateMemberFolders(library, who.userId, idsOf(folders));
    if (!result.ok) {
      setProblem(result.problem);
    }
    await reload();
    setBusy(false);
  }

  async function onLimit(member: Member) {
    const current = member.storageLimitBytes;
    const answer = await askFor({
      title: `How much may ${member.displayName} store?`,
      label: "Gigabytes",
      initial: current === null ? "" : String(Number((current / GIGABYTE).toFixed(2))),
      hint: "Leave it empty for no limit.",
      inputMode: "decimal",
      allowEmpty: true,
      action: "Save",
    });
    if (answer === null) {
      return;
    }
    const gigabytes = Number(answer.trim().replace(",", "."));
    if (answer.trim() !== "" && !(Number.isFinite(gigabytes) && gigabytes >= 0)) {
      setProblem({
        code: "bad_request",
        detail: "Enter a number of gigabytes, such as 50.",
      });
      return;
    }
    void onUpdate(member, {
      storageLimitBytes: answer.trim() === "" ? null : Math.round(gigabytes * GIGABYTE),
    });
  }

  async function onRemove(member: Member) {
    const confirmed = await confirmThat({
      title: `Remove ${member.displayName}?`,
      detail: "They lose access immediately. Files they added stay in the library.",
      action: "Remove",
      danger: true,
    });
    if (!confirmed) {
      return;
    }

    setBusy(true);
    const result = await removeMember(library, member.userId);

    if (!result.ok) {
      setProblem(result.problem);
    }

    await reload();
    setBusy(false);
  }

  async function onCopy() {
    if (!link) {
      return;
    }

    try {
      await navigator.clipboard.writeText(link);
      setCopied(true);
    } catch {
      // The link is on screen and selectable; a refused clipboard is not
      // worth an error message.
      setCopied(false);
    }
  }

  if (state.phase === "loading") {
    return <PendingState label="Loading people…" />;
  }

  if (state.phase === "failed") {
    return (
      <ErrorState
        title="People could not be loaded"
        description={state.problem.detail}
        actionLabel="Try again"
        onAction={() => void reload({ showPending: true })}
      />
    );
  }

  const { members, invitations } = state.data;

  return (
    <>
      <ul className={styles.list}>
        {members.map((member) => (
          <li key={member.userId} className={styles.row}>
            <span className={styles.words}>
              <span className={styles.name}>{member.displayName}</span>
              <span className={styles.meta}>
                {describe(member, isOwner)}
              </span>
            </span>
            {isOwner && member.role !== "owner" ? (
              <span className={styles.controls}>
                <select
                  className={formStyles.select}
                  aria-label={`What ${member.displayName} can do`}
                  value={member.role}
                  disabled={busy}
                  onChange={(event) =>
                    void onRole(member, event.target.value === "viewer" ? "viewer" : "member")
                  }
                >
                  <option value="member">{ROLE_LABELS.member}</option>
                  <option value="viewer">{ROLE_LABELS.viewer}</option>
                </select>
                <Button variant="quiet" onClick={() => setChoosing(member)} disabled={busy}>
                  Folders<Hidden> {member.displayName} can see</Hidden>
                </Button>
                <Button variant="quiet" onClick={() => void onLimit(member)} disabled={busy}>
                  Limit<Hidden> what {member.displayName} stores</Hidden>
                </Button>
                <Button variant="quiet" onClick={() => void onRemove(member)} disabled={busy}>
                  Remove<Hidden> {member.displayName}</Hidden>
                </Button>
              </span>
            ) : null}
          </li>
        ))}
      </ul>

      {isOwner ? (
        <>
          <div className={styles.actions}>
            <select
              className={formStyles.select}
              aria-label="What the person you invite can do"
              value={inviteRole}
              onChange={(event) =>
                setInviteRole(event.target.value === "viewer" ? "viewer" : "member")
              }
            >
              <option value="member">{ROLE_LABELS.member}</option>
              <option value="viewer">{ROLE_LABELS.viewer}</option>
            </select>
            <Button onClick={() => setChoosing("invitation")} disabled={busy}>
              {inviteFolders === null
                ? "Sees the whole library"
                : `Sees ${inviteFolders.length} folder${inviteFolders.length === 1 ? "" : "s"}`}
              <Hidden>, change</Hidden>
            </Button>
            <Button variant="primary" onClick={() => void onInvite()} disabled={busy}>
              Invite someone
            </Button>
          </div>

          {link ? (
            <>
              <p className={styles.meta}>
                Send this link to the person you are inviting. It works once, expires in{" "}
                {INVITATION_DAYS} days, and is not shown again.
              </p>
              <div className={styles.linkRow}>
                <input
                  className={formStyles.input}
                  readOnly
                  value={link}
                  aria-label="Invitation link"
                  onFocus={(event) => event.target.select()}
                />
                <Button onClick={() => void onCopy()}>{copied ? "Copied" : "Copy"}</Button>
              </div>
            </>
          ) : null}

          {invitations.length > 0 ? (
            <ul className={styles.list}>
              {invitations.map((invitation) => (
                <li key={invitation.id} className={styles.row}>
                  <span className={styles.meta}>
                    Invitation sent {formatDate(invitation.createdAt)} · expires{" "}
                    {formatDate(invitation.expiresAt)} · not used yet
                    {invitation.folders ? ` · ${onlySees(invitation.folders)}` : ""}
                  </span>
                  <Button variant="quiet" onClick={() => void onRevoke(invitation)} disabled={busy}>
                    Revoke
                  </Button>
                </li>
              ))}
            </ul>
          ) : null}
        </>
      ) : null}

      {choosing ? (
        <FolderAccessDialog
          library={library}
          who={choosing === "invitation" ? null : choosing.displayName}
          initial={choosing === "invitation" ? inviteFolders : choosing.folders}
          onSave={(folders) => void onFolders(folders)}
          onClose={() => setChoosing(null)}
        />
      ) : null}
      {problem ? <ErrorState title="That did not work" description={problem.detail} /> : null}
    </>
  );
}

function idsOf(folders: FolderRef[] | null): string[] | null {
  return folders?.map((folder) => folder.id) ?? null;
}

function onlySees(folders: FolderRef[]): string {
  return folders.length === 0
    ? "sees nothing: the folders chosen are gone"
    : `sees only ${folders.map((folder) => folder.path).join(", ")}`;
}

/** What to say beside a name, leaving out what the controls below say. */
function describe(member: Member, isOwner: boolean): string {
  const parts: string[] = [];
  if (!isOwner || member.role === "owner") {
    parts.push(ROLE_LABELS[member.role]);
  }
  if (member.isYou) {
    parts.push("you");
  }
  if (member.folders) {
    parts.push(onlySees(member.folders));
  }
  if (member.usedBytes !== null && member.role !== "owner") {
    const limit =
      member.storageLimitBytes === null ? "" : ` of ${formatBytes(member.storageLimitBytes)}`;
    parts.push(`${formatBytes(member.usedBytes)}${limit} stored`);
  }
  const line = parts.join(" · ");
  return line.charAt(0).toUpperCase() + line.slice(1);
}
