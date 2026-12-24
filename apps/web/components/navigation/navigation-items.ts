import type { IconName } from "@/components/ui/icon";

/**
 * The primary destinations. One list drives the desktop sidebar and the
 * mobile bar so the two can never drift apart.
 */
export type NavigationItem = {
  href: string;
  label: string;
  icon: IconName;
  /**
   * Where it is shown. A sidebar has room for everything; a bottom bar
   * holds five, so there the rest are gathered under More.
   */
  shown: "always" | "sidebar" | "bar";
  /** Starts a new group in the sidebar. */
  group?: "library" | "end";
  /** Other addresses this destination stands for. */
  covers?: readonly string[];
};

export const NAVIGATION_ITEMS: readonly NavigationItem[] = [
  { href: "/", label: "Home", icon: "home", shown: "always" },
  { href: "/files", label: "Files", icon: "files", shown: "always" },
  { href: "/photos", label: "Photos", icon: "photos", shown: "always" },
  { href: "/search", label: "Search", icon: "search", shown: "always" },
  { href: "/shared", label: "Shared links", icon: "link", shown: "sidebar", group: "library" },
  { href: "/trash", label: "Trash", icon: "trash", shown: "sidebar" },
  {
    href: "/settings",
    label: "Settings",
    icon: "settings",
    shown: "sidebar",
    group: "end",
    covers: ["/backup", "/pair"],
  },
  {
    href: "/more",
    label: "More",
    icon: "more",
    shown: "bar",
    covers: ["/shared", "/trash", "/settings", "/backup", "/pair"],
  },
] as const;

/**
 * Marks the deepest matching destination as current so `/files/holiday`
 * still highlights Files without also highlighting Home.
 */
export function isCurrent(pathname: string, href: string): boolean {
  if (href === "/") {
    return pathname === "/";
  }

  return pathname === href || pathname.startsWith(`${href}/`);
}
