import type { IconName } from "@/components/ui/icon";
import type { Item } from "@/lib/api/types";

/** Text that arrives with a type of its own, or none. */
const TEXT_NAMES = /\.(txt|md|csv|tsv|json|ya?ml|toml|ini|conf|log|xml|srt|vtt)$/i;
const ARCHIVE_NAMES = /\.(zip|tar|gz|tgz|7z|rar|bz2|xz|zst)$/i;
const DOCUMENT_NAMES = /\.(pdf|docx?|odt|rtf|pages|xlsx?|ods|pptx?|odp|epub)$/i;

type Named = Pick<Item, "name" | "contentType">;

export function isAudio(item: Named): boolean {
  return item.contentType?.startsWith("audio/") ?? false;
}

export function isText(item: Named): boolean {
  return (item.contentType?.startsWith("text/") ?? false) || TEXT_NAMES.test(item.name);
}

/** The drawing that says what an item is, where there is no picture. */
export function kindIcon(item: Pick<Item, "name" | "contentType" | "kind">): IconName {
  if (item.kind === "folder") return "folder";
  if (isAudio(item)) return "audio";
  if (isText(item) || DOCUMENT_NAMES.test(item.name)) return "document";
  if (ARCHIVE_NAMES.test(item.name)) return "archive";
  return "file";
}
