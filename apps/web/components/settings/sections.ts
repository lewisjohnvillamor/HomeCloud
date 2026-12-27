import { useServerOwner } from "@/components/session/session-provider";
import type { IconName } from "@/components/ui/icon";

type Section = { href: string; label: string; icon: IconName; serverOwner?: boolean };

const SETTINGS: readonly Section[] = [
  { href: "/settings", label: "Account", icon: "user" },
  { href: "/settings/people", label: "People", icon: "people" },
  { href: "/settings/library", label: "Library", icon: "library" },
  { href: "/settings/devices", label: "Devices", icon: "devices" },
  { href: "/settings/ai", label: "Private AI", icon: "ai" },
  { href: "/settings/backup", label: "Server backup", icon: "backup", serverOwner: true },
];

/**
 * The settings pages this person can use, in order. More lists the same
 * ones on a phone.
 */
export function useSettingsSections(): readonly Section[] {
  const owner = useServerOwner();

  return SETTINGS.filter((section) => owner || !section.serverOwner);
}
