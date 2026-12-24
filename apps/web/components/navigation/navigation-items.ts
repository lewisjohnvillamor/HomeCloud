/**
 * The primary destinations. One list drives the desktop bar and the
 * mobile bar so the two can never drift apart.
 */
export type NavigationItem = {
  href: string;
  label: string;
  /**
   * Where it is shown. The bar along the top has room for everything; the one
   * along the bottom of a phone holds five, so there the rest are gathered under More.
   */
  shown: "always" | "top" | "bottom";
  /** Other addresses this destination stands for. */
  covers?: readonly string[];
};

export const NAVIGATION_ITEMS: readonly NavigationItem[] = [
  { href: "/", label: "Home", shown: "always" },
  { href: "/files", label: "Files", shown: "always" },
  { href: "/photos", label: "Photos", shown: "always" },
  { href: "/search", label: "Search", shown: "always" },
  { href: "/shared", label: "Shared links", shown: "top" },
  { href: "/trash", label: "Trash", shown: "top" },
  {
    href: "/settings",
    label: "Settings",
    shown: "top",
    covers: ["/backup", "/pair"],
  },
  {
    href: "/more",
    label: "More",
    shown: "bottom",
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
