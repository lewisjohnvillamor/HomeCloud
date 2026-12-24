import { film } from "./film";

/**
 * The red pencil ring that marks a favorite. Decorative to a screen
 * reader: the button beside it says whether the photo is one.
 */
export function Ring() {
  return (
    <svg
      className={film.ring}
      viewBox="0 0 200 140"
      preserveAspectRatio="none"
      fill="none"
      stroke="currentColor"
      strokeWidth="3.5"
      strokeLinecap="round"
      aria-hidden="true"
      focusable="false"
    >
      <path
        vectorEffect="non-scaling-stroke"
        d="M150 9C95 1 22 8 9 52c-9 40 22 78 92 80 62 2 92-30 90-68C189 30 150 8 96 14"
      />
    </svg>
  );
}
