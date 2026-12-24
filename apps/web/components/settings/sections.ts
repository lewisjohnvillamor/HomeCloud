import type { IconName } from "@/components/ui/icon";

/** The settings pages, in order. More lists the same ones on a phone. */
export const SETTINGS: readonly { href: string; label: string; icon: IconName }[] = [
  { href: "/settings", label: "Account", icon: "user" },
  { href: "/settings/people", label: "People", icon: "people" },
  { href: "/settings/library", label: "Library", icon: "library" },
  { href: "/settings/devices", label: "Devices", icon: "devices" },
  { href: "/settings/ai", label: "Private AI", icon: "ai" },
];
