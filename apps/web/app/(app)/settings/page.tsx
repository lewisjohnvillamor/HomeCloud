"use client";

import { PasskeySection } from "@/components/passkeys/passkey-section";
import { RecoverySection } from "@/components/session/recovery-section";
import { useSession } from "@/components/session/session-provider";
import { Panel } from "@/components/settings/panel";
import { Button } from "@/components/ui/button";
import { Icon } from "@/components/ui/icon";

export default function AccountPage() {
  const { state, signOut } = useSession();
  const name =
    state.phase === "signed-in" ? (state.session.displayName ?? "this account") : "…";

  return (
    <>
      <Panel
        id="account"
        title="Account"
        detail={
          <>
            Signed in as <strong>{name}</strong>
          </>
        }
      >
        <Button onClick={() => void signOut()}>
          <Icon name="sign-out" />
          Sign out
        </Button>
      </Panel>
      <Panel
        id="passkeys"
        title="Passkeys"
        detail="Sign in with your fingerprint, face or device PIN. Your password keeps working."
      >
        <PasskeySection />
      </Panel>
      <Panel
        id="recovery"
        title="Recovery code"
        detail="The way back in if you forget your password. Keep it somewhere that is not this device."
      >
        <RecoverySection />
      </Panel>
    </>
  );
}
