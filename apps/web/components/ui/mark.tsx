/** A house in a cloud: the product's name, drawn. */
export function Mark({ size = "1.75rem" }: { size?: string }) {
  return (
    <svg
      viewBox="0 0 32 32"
      width={size}
      height={size}
      aria-hidden="true"
      focusable="false"
    >
      <path
        fill="var(--focus)"
        d="M9.2 26A7.2 7.2 0 0 1 8.1 11.7a9 9 0 0 1 17.1 2.4A6 6 0 0 1 24 26Z"
      />
      <path fill="var(--on-focus)" d="m16.5 12.6 5.4 4.7V23h-3.8v-3.6h-3.2V23h-3.8v-5.7Z" />
    </svg>
  );
}
