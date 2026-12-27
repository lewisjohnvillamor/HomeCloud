"use client";

import { PeopleSection } from "@/components/people/people-section";
import { useActiveLibrary } from "@/components/session/session-provider";
import { NoLibrary, Panel } from "@/components/settings/panel";

export default function PeoplePage() {
  const library = useActiveLibrary();
  const isOwner = library?.role === "owner";

  return (
    <Panel
      id="people"
      title="People"
      detail={
        isOwner
          ? "Who can open this library, how much of it they see, what they can do in it, and how much they may store."
          : "Who can open this library. Its owner decides who that is."
      }
    >
      {library ? <PeopleSection library={library.id} isOwner={isOwner} /> : <NoLibrary />}
    </Panel>
  );
}
