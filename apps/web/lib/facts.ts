import type { Item } from "@/lib/api/types";
import { formatBytes, formatDate, formatTaken } from "@/lib/format";

/** What is known about a file, in words, leaving out what is not. */
export function factsOf(item: Item): [name: string, value: string][] {
  const facts: [string, string | null][] = [
    ["Taken", item.takenAt ? formatTaken(item.takenAt) : null],
    ["Camera", item.camera],
    [
      "Place",
      item.latitude !== null && item.longitude !== null
        ? `${item.latitude.toFixed(4)}, ${item.longitude.toFixed(4)}`
        : null,
    ],
    ["Changed", item.modifiedAt ? formatDate(item.modifiedAt) : null],
    ["Size", item.kind === "folder" ? null : formatBytes(item.sizeBytes)],
    ["Pixels", item.width && item.height ? `${item.width} × ${item.height}` : null],
    ["Where", item.path],
  ];

  return facts.filter((fact): fact is [string, string] => Boolean(fact[1]));
}
