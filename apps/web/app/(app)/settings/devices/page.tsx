"use client";

import Link from "next/link";
import { DriveSection } from "@/components/drive/drive-section";
import {
  useActiveLibrary,
  useCanManage,
  useSeesAll,
  useSession,
} from "@/components/session/session-provider";
import { NoLibrary, Panel } from "@/components/settings/panel";
import { TvSection } from "@/components/tv/tv-section";
import { buttonStyles } from "@/components/ui/button";
import { Icon } from "@/components/ui/icon";
import rows from "@/components/ui/rows.module.css";

export default function DevicesPage() {
  const { state } = useSession();
  const library = useActiveLibrary();
  const canManage = useCanManage();
  const seesAll = useSeesAll();

  return (
    <>
      <Panel
        id="drive"
        title="Network drive"
        detail="Open the library in Finder, Windows Explorer or a phone’s file app. Deleting there moves files to the trash here, and saving over a file keeps the earlier version."
      >
        <DriveSection
          userName={state.phase === "signed-in" ? (state.session.displayName ?? "") : ""}
        />
      </Panel>

      {canManage ? (
        <Panel
          id="backup"
          title="Phone backup"
          detail="Send a phone’s photos here, skipping what is already saved. Open this page on the phone itself."
        >
          <Link className={buttonStyles.button} href="/backup">
            <Icon name="phone" />
            Back up this phone
          </Link>
        </Panel>
      ) : null}

      {seesAll ? (
        <Panel
          id="televisions"
          title="Televisions"
          detail="Your photos on a big screen, driven with a remote. Open this address followed by /tv in the television’s browser, then connect it with the code it shows."
        >
          {library ? <TvSection library={library.id} /> : <NoLibrary />}
          <div className={rows.actions}>
            {canManage ? (
              <Link className={buttonStyles.button} href="/pair">
                <Icon name="plus" />
                Connect a television
              </Link>
            ) : null}
            <a className={buttonStyles.button} href="/tv">
              <Icon name="tv" />
              Open the TV view here
            </a>
          </div>
        </Panel>
      ) : null}
    </>
  );
}
