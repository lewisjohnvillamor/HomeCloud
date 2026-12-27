/**
 * Wire types, mirrored from the Rust API, plus the parsers that keep an
 * unexpected payload from flowing into the UI as `undefined`.
 */

export type Item = {
  id: string;
  name: string;
  path: string;
  kind: "file" | "folder";
  sizeBytes: number;
  contentType: string | null;
  modifiedAt: string | null;
  /** When the picture was taken, as the camera recorded it. */
  takenAt: string | null;
  /** The camera, as one line: "Fujifilm X100V". */
  camera: string | null;
  isImage: boolean;
  isVideo: boolean;
  /** Where the picture was taken. Never present on a shared link. */
  latitude: number | null;
  longitude: number | null;
  /** The picture the right way up, once the server has read its size. */
  width: number | null;
  height: number | null;
  trashed: boolean;
};

type Breadcrumb = { name: string; path: string };

export type Browse = {
  folder: Item | null;
  breadcrumb: Breadcrumb[];
  items: Item[];
  /** False where this person may only look, or only pass through. */
  canChange: boolean;
};

export type Library = {
  id: string;
  name: string;
  role: string;
  rootPath: string | null;
  /** False for someone who can see only some of its folders. */
  whole: boolean;
};

export type Session = {
  authenticated: boolean;
  userId: string | null;
  displayName: string | null;
  /** Whether this is the person whose server it is. */
  serverOwner: boolean;
  /**
   * Present only on the response that creates or recovers an account.
   * Shown once and never returned again, so the UI has to display it
   * there and then.
   */
  recoveryCode: string | null;
};

export type ScanStatus = {
  running: boolean;
  finishedAt: string | null;
  scanned: number | null;
  missing: number | null;
  error: string | null;
};

function record(value: unknown): Record<string, unknown> | undefined {
  return typeof value === "object" && value !== null && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : undefined;
}

function text(value: unknown): string | null {
  return typeof value === "string" ? value : null;
}

export function parseItem(value: unknown): Item | undefined {
  const raw = record(value);
  if (!raw) {
    return undefined;
  }

  const { id, name, path, kind } = raw;
  if (
    typeof id !== "string" ||
    typeof name !== "string" ||
    typeof path !== "string" ||
    (kind !== "file" && kind !== "folder")
  ) {
    return undefined;
  }

  return {
    id,
    name,
    path,
    kind,
    sizeBytes: typeof raw.size_bytes === "number" ? raw.size_bytes : 0,
    contentType: text(raw.content_type),
    modifiedAt: text(raw.modified_at),
    takenAt: text(raw.taken_at),
    camera: text(raw.camera),
    latitude: typeof raw.latitude === "number" ? raw.latitude : null,
    longitude: typeof raw.longitude === "number" ? raw.longitude : null,
    width: typeof raw.width === "number" ? raw.width : null,
    height: typeof raw.height === "number" ? raw.height : null,
    isImage: raw.is_image === true,
    isVideo: raw.is_video === true,
    trashed: raw.trashed === true,
  };
}

export function parseItems(value: unknown): Item[] | undefined {
  if (!Array.isArray(value)) {
    return undefined;
  }

  const items: Item[] = [];
  for (const entry of value) {
    const item = parseItem(entry);
    if (!item) {
      return undefined;
    }
    items.push(item);
  }

  return items;
}

export function parseBrowse(value: unknown): Browse | undefined {
  const raw = record(value);
  if (!raw) {
    return undefined;
  }

  const items = parseItems(raw.items);
  if (!items) {
    return undefined;
  }

  const folder = raw.folder === null || raw.folder === undefined ? null : parseItem(raw.folder);
  if (folder === undefined) {
    return undefined;
  }

  const breadcrumb: Breadcrumb[] = [];
  if (Array.isArray(raw.breadcrumb)) {
    for (const entry of raw.breadcrumb) {
      const crumb = record(entry);
      if (!crumb || typeof crumb.name !== "string" || typeof crumb.path !== "string") {
        return undefined;
      }
      breadcrumb.push({ name: crumb.name, path: crumb.path });
    }
  }

  return { folder, breadcrumb, items, canChange: raw.can_change === true };
}

export function parseLibraries(value: unknown): Library[] | undefined {
  if (!Array.isArray(value)) {
    return undefined;
  }

  const libraries: Library[] = [];
  for (const entry of value) {
    const raw = record(entry);
    if (!raw || typeof raw.id !== "string" || typeof raw.name !== "string") {
      return undefined;
    }
    libraries.push({
      id: raw.id,
      name: raw.name,
      role: typeof raw.role === "string" ? raw.role : "member",
      rootPath: text(raw.root_path),
      whole: raw.whole === true,
    });
  }

  return libraries;
}

export function parseSession(value: unknown): Session | undefined {
  const raw = record(value);
  if (!raw || typeof raw.authenticated !== "boolean") {
    return undefined;
  }

  return {
    authenticated: raw.authenticated,
    userId: text(raw.user_id),
    displayName: text(raw.display_name),
    serverOwner: raw.server_owner === true,
    recoveryCode: text(raw.recovery_code),
  };
}

export function parseScanStatus(value: unknown): ScanStatus | undefined {
  const raw = record(value);
  if (!raw || typeof raw.running !== "boolean") {
    return undefined;
  }

  const summary = record(raw.last_summary);

  return {
    running: raw.running,
    finishedAt: text(raw.finished_at),
    scanned: typeof summary?.scanned === "number" ? summary.scanned : null,
    missing: typeof summary?.missing === "number" ? summary.missing : null,
    error: text(raw.last_error),
  };
}

export type Share = {
  id: string;
  itemId: string;
  itemName: string;
  createdAt: string;
  expiresAt: string | null;
  accessCount: number;
  /** Whether opening the link also needs a password. */
  protected: boolean;
  /** Present only on the response that created the share. */
  token: string | null;
};

export function parseShare(value: unknown): Share | undefined {
  const raw = record(value);
  if (!raw || typeof raw.id !== "string" || typeof raw.item_id !== "string") {
    return undefined;
  }

  return {
    id: raw.id,
    itemId: raw.item_id,
    itemName: typeof raw.item_name === "string" ? raw.item_name : "",
    createdAt: text(raw.created_at) ?? "",
    expiresAt: text(raw.expires_at),
    accessCount: typeof raw.access_count === "number" ? raw.access_count : 0,
    protected: raw.protected === true,
    token: text(raw.token),
  };
}

export function parseShares(value: unknown): Share[] | undefined {
  if (!Array.isArray(value)) {
    return undefined;
  }

  const shares: Share[] = [];
  for (const entry of value) {
    const share = parseShare(entry);
    if (!share) {
      return undefined;
    }
    shares.push(share);
  }

  return shares;
}

/** What a visitor holding a share link can see. */
export type PublicShare = {
  /** Present when the link points at an album rather than an item. */
  album: { name: string; itemCount: number } | null;
  item: Item;
  items: Item[];
  relativePath: string;
};

export function parsePublicShare(value: unknown): PublicShare | undefined {
  const raw = record(value);
  if (!raw) {
    return undefined;
  }

  const item = parseItem(raw.item);
  const items = parseItems(raw.items);
  if (!item || !items) {
    return undefined;
  }

  const album = record(raw.album);

  return {
    album:
      album && typeof album.name === "string"
        ? {
            name: album.name,
            itemCount: typeof album.item_count === "number" ? album.item_count : 0,
          }
        : null,
    item,
    items,
    relativePath: typeof raw.relative_path === "string" ? raw.relative_path : "",
  };
}

export type Member = {
  userId: string;
  displayName: string;
  role: MemberRole;
  addedAt: string;
  isYou: boolean;
  /** Null for no limit, or when it is not this person's to know. */
  storageLimitBytes: number | null;
  /** Null when it is not this person's to know. */
  usedBytes: number | null;
  /** The only folders they see. Null for all, or when it is not this person's to know. */
  folders: FolderRef[] | null;
};

export type FolderRef = { id: string; path: string };

function parseFolderRefs(value: unknown): FolderRef[] | null {
  if (!Array.isArray(value)) {
    return null;
  }
  return value.flatMap((entry) => {
    const raw = record(entry);
    return raw && typeof raw.id === "string" && typeof raw.path === "string"
      ? [{ id: raw.id, path: raw.path }]
      : [];
  });
}

/** `viewer` may look and change nothing. */
type MemberRole = "owner" | "member" | "viewer";

export function parseMembers(value: unknown): Member[] | undefined {
  if (!Array.isArray(value)) {
    return undefined;
  }

  const members: Member[] = [];
  for (const entry of value) {
    const raw = record(entry);
    if (!raw || typeof raw.user_id !== "string" || typeof raw.display_name !== "string") {
      return undefined;
    }

    members.push({
      userId: raw.user_id,
      displayName: raw.display_name,
      role: raw.role === "owner" || raw.role === "member" ? raw.role : "viewer",
      addedAt: text(raw.added_at) ?? "",
      isYou: raw.is_you === true,
      storageLimitBytes:
        typeof raw.storage_limit_bytes === "number" ? raw.storage_limit_bytes : null,
      usedBytes: typeof raw.used_bytes === "number" ? raw.used_bytes : null,
      folders: parseFolderRefs(raw.folders),
    });
  }

  return members;
}

export type Invitation = {
  id: string;
  libraryName: string;
  invitedBy: string;
  createdAt: string;
  expiresAt: string;
  /** Present only on the response that created it. */
  token: string | null;
  /** The only folders it opens; null for the whole library. */
  folders: FolderRef[] | null;
};

export function parseInvitation(value: unknown): Invitation | undefined {
  const raw = record(value);
  if (!raw || typeof raw.id !== "string") {
    return undefined;
  }

  return {
    id: raw.id,
    libraryName: text(raw.library_name) ?? "",
    invitedBy: text(raw.invited_by) ?? "",
    createdAt: text(raw.created_at) ?? "",
    expiresAt: text(raw.expires_at) ?? "",
    token: text(raw.token),
    folders: parseFolderRefs(raw.folders),
  };
}

export function parseInvitations(value: unknown): Invitation[] | undefined {
  if (!Array.isArray(value)) {
    return undefined;
  }

  const invitations: Invitation[] = [];
  for (const entry of value) {
    const invitation = parseInvitation(entry);
    if (!invitation) {
      return undefined;
    }
    invitations.push(invitation);
  }

  return invitations;
}

/** What someone holding an invitation is told before accepting. */
export type InvitationPreview = {
  libraryName: string;
  invitedBy: string;
  expiresAt: string;
};

export function parseInvitationPreview(value: unknown): InvitationPreview | undefined {
  const raw = record(value);
  if (!raw || typeof raw.library_name !== "string") {
    return undefined;
  }

  return {
    libraryName: raw.library_name,
    invitedBy: text(raw.invited_by) ?? "",
    expiresAt: text(raw.expires_at) ?? "",
  };
}

/** A search hit: an item plus why it matched. */
export type SearchResult = Item & {
  /** `filters`: no words were asked for; it fits the kind and dates. */
  matched: "name" | "content" | "name_and_content" | "objects" | "filters";
  /** Passage around a content match, marked with `<<` and `>>`. */
  snippet: string | null;
  /**
   * What a model recognised in the picture, when that matched. Inferred,
   * so it is shown as such and never as something the file says.
   */
  objects: string[];
};

export function parseSearchResults(value: unknown): SearchResult[] | undefined {
  if (!Array.isArray(value)) {
    return undefined;
  }

  const results: SearchResult[] = [];
  for (const entry of value) {
    const item = parseItem(entry);
    const raw = record(entry);
    if (!item || !raw) {
      return undefined;
    }

    const matched = raw.matched;
    const objects = Array.isArray(raw.objects)
      ? raw.objects.filter((label): label is string => typeof label === "string")
      : [];

    results.push({
      ...item,
      matched:
        matched === "content" ||
        matched === "name_and_content" ||
        matched === "name" ||
        matched === "objects" ||
        matched === "filters"
          ? matched
          : "name",
      snippet: text(raw.snippet),
      objects,
    });
  }

  return results;
}

/** What a remote model understood a question as. Shown, never hidden. */
export type Understood = {
  words: string;
  kind: "any" | "photos" | "videos" | "documents";
  /** `YYYY-MM-DD`, inclusive. */
  from: string | null;
  to: string | null;
};

/** An answer to a question: what was understood, and what matched it here. */
export type AskAnswer = { understood: Understood; results: SearchResult[] };

export function parseAskAnswer(value: unknown): AskAnswer | undefined {
  const raw = record(value);
  const understood = record(raw?.understood);
  const results = parseSearchResults(raw?.results);
  if (!raw || !understood || !results) {
    return undefined;
  }

  const kind = understood.kind;
  return {
    understood: {
      words: text(understood.words) ?? "",
      kind: kind === "photos" || kind === "videos" || kind === "documents" ? kind : "any",
      from: text(understood.from),
      to: text(understood.to),
    },
    results,
  };
}

/**
 * Splits a server-highlighted snippet into plain and matched segments.
 *
 * The server marks matches with `<<` and `>>` rather than HTML so a
 * document's own contents can never become markup on the page.
 */
export function snippetSegments(snippet: string): { text: string; matched: boolean }[] {
  const segments: { text: string; matched: boolean }[] = [];
  let rest = snippet;

  while (rest.length > 0) {
    const start = rest.indexOf("<<");
    const end = start === -1 ? -1 : rest.indexOf(">>", start);

    if (start === -1 || end === -1) {
      segments.push({ text: rest, matched: false });
      break;
    }

    if (start > 0) {
      segments.push({ text: rest.slice(0, start), matched: false });
    }
    segments.push({ text: rest.slice(start + 2, end), matched: true });
    rest = rest.slice(end + 2);
  }

  return segments.filter((segment) => segment.text.length > 0);
}

/** Something other than a browser that can open the library. */
export type ConnectedDevice = {
  id: string;
  name: string;
  createdAt: string;
  lastUsedAt: string | null;
  /** Present only in the answer that creates it. */
  password: string | null;
};

export function parseDevice(value: unknown): ConnectedDevice | undefined {
  const raw = record(value);
  if (!raw || typeof raw.id !== "string" || typeof raw.name !== "string") {
    return undefined;
  }
  return {
    id: raw.id,
    name: raw.name,
    createdAt: text(raw.created_at) ?? "",
    lastUsedAt: text(raw.last_used_at),
    password: text(raw.password),
  };
}

export function parseDevices(value: unknown): ConnectedDevice[] | undefined {
  if (!Array.isArray(value)) {
    return undefined;
  }
  const devices = value.map(parseDevice);
  return devices.every((device) => device !== undefined) ? devices : undefined;
}

export type RegisteredPasskey = {
  id: string;
  nickname: string;
  createdAt: string;
  lastUsedAt: string | null;
};

export function parsePasskeys(value: unknown): RegisteredPasskey[] | undefined {
  if (!Array.isArray(value)) {
    return undefined;
  }

  const passkeys: RegisteredPasskey[] = [];
  for (const entry of value) {
    const raw = record(entry);
    if (!raw || typeof raw.id !== "string" || typeof raw.nickname !== "string") {
      return undefined;
    }

    passkeys.push({
      id: raw.id,
      nickname: raw.nickname,
      createdAt: text(raw.created_at) ?? "",
      lastUsedAt: text(raw.last_used_at),
    });
  }

  return passkeys;
}

/** A WebAuthn challenge, passed to the browser untouched. */
export type Challenge = { ceremonyId: string; options: unknown };

export function parseChallenge(value: unknown): Challenge | undefined {
  const raw = record(value);
  if (!raw || typeof raw.ceremony_id !== "string" || raw.options === undefined) {
    return undefined;
  }

  return { ceremonyId: raw.ceremony_id, options: raw.options };
}

/** A deterministic collection shown on the TV and the home screen. */
export type MemoryGroup = {
  /** Stable across requests, so hiding one keeps it hidden. */
  key: string;
  title: string;
  subtitle: string;
  items: Item[];
};

export function parseMemories(value: unknown): MemoryGroup[] | undefined {
  if (!Array.isArray(value)) {
    return undefined;
  }

  const groups: MemoryGroup[] = [];
  for (const entry of value) {
    const raw = record(entry);
    const items = raw ? parseItems(raw.items) : undefined;
    if (!raw || !items || typeof raw.title !== "string") {
      return undefined;
    }

    groups.push({
      key: typeof raw.key === "string" ? raw.key : "",
      title: raw.title,
      subtitle: typeof raw.subtitle === "string" ? raw.subtitle : "",
      items,
    });
  }

  return groups;
}

/** A television paired with a library. */
export type TvDevice = {
  id: string;
  name: string;
  createdAt: string;
  lastSeenAt: string | null;
};

export function parseTvDevice(value: unknown): TvDevice | undefined {
  const raw = record(value);
  if (!raw || typeof raw.id !== "string" || typeof raw.name !== "string") {
    return undefined;
  }

  return {
    id: raw.id,
    name: raw.name,
    createdAt: text(raw.created_at) ?? "",
    lastSeenAt: text(raw.last_seen_at),
  };
}

export function parseTvDevices(value: unknown): TvDevice[] | undefined {
  if (!Array.isArray(value)) {
    return undefined;
  }

  const devices: TvDevice[] = [];
  for (const entry of value) {
    const device = parseTvDevice(entry);
    if (!device) {
      return undefined;
    }
    devices.push(device);
  }

  return devices;
}

/** What a television is shown while it waits to be approved. */
export type Pairing = { code: string; pollToken: string; expiresAt: string };

export function parsePairing(value: unknown): Pairing | undefined {
  const raw = record(value);
  if (!raw || typeof raw.code !== "string" || typeof raw.poll_token !== "string") {
    return undefined;
  }

  return {
    code: raw.code,
    pollToken: raw.poll_token,
    expiresAt: text(raw.expires_at) ?? "",
  };
}

/** The answer to "has anyone approved this screen yet?" */
export type PairingStatus = {
  status: "pending" | "approved";
  token: string | null;
  libraryName: string | null;
};

export function parsePairingStatus(value: unknown): PairingStatus | undefined {
  const raw = record(value);
  if (!raw || (raw.status !== "pending" && raw.status !== "approved")) {
    return undefined;
  }

  return {
    status: raw.status,
    token: text(raw.token),
    libraryName: text(raw.library_name),
  };
}

/** A curated set of pictures inside a library. */
export type Album = {
  id: string;
  name: string;
  createdAt: string;
  itemCount: number;
  coverItemId: string | null;
};

export function parseAlbum(value: unknown): Album | undefined {
  const raw = record(value);
  if (!raw || typeof raw.id !== "string" || typeof raw.name !== "string") {
    return undefined;
  }

  return {
    id: raw.id,
    name: raw.name,
    createdAt: text(raw.created_at) ?? "",
    itemCount: typeof raw.item_count === "number" ? raw.item_count : 0,
    coverItemId: text(raw.cover_item_id),
  };
}

export function parseAlbums(value: unknown): Album[] | undefined {
  if (!Array.isArray(value)) {
    return undefined;
  }

  const albums: Album[] = [];
  for (const entry of value) {
    const album = parseAlbum(entry);
    if (!album) {
      return undefined;
    }
    albums.push(album);
  }

  return albums;
}

export type AlbumContents = { album: Album; items: Item[] };

export function parseAlbumContents(value: unknown): AlbumContents | undefined {
  const raw = record(value);
  if (!raw) {
    return undefined;
  }

  const album = parseAlbum(raw.album);
  const items = parseItems(raw.items);

  return album && items ? { album, items } : undefined;
}

/** A link that lets someone send files into one folder. */
export type UploadRequest = {
  id: string;
  itemId: string;
  folderName: string;
  title: string;
  createdAt: string;
  expiresAt: string | null;
  maxFiles: number;
  maxBytes: number;
  receivedFiles: number;
  receivedBytes: number;
  /** Present only on the response that created the link. */
  token: string | null;
};

export function parseUploadRequest(value: unknown): UploadRequest | undefined {
  const raw = record(value);
  if (!raw || typeof raw.id !== "string" || typeof raw.title !== "string") {
    return undefined;
  }

  const count = (field: unknown) => (typeof field === "number" ? field : 0);

  return {
    id: raw.id,
    itemId: text(raw.item_id) ?? "",
    folderName: text(raw.folder_name) ?? "",
    title: raw.title,
    createdAt: text(raw.created_at) ?? "",
    expiresAt: text(raw.expires_at),
    maxFiles: count(raw.max_files),
    maxBytes: count(raw.max_bytes),
    receivedFiles: count(raw.received_files),
    receivedBytes: count(raw.received_bytes),
    token: text(raw.token),
  };
}

export function parseUploadRequests(value: unknown): UploadRequest[] | undefined {
  if (!Array.isArray(value)) {
    return undefined;
  }

  const links: UploadRequest[] = [];
  for (const entry of value) {
    const link = parseUploadRequest(entry);
    if (!link) {
      return undefined;
    }
    links.push(link);
  }

  return links;
}

/** What someone holding an upload link is told. Never the contents. */
export type PublicUploadRequest = {
  title: string;
  folderName: string;
  filesLeft: number;
  bytesLeft: number;
};

export function parsePublicUploadRequest(value: unknown): PublicUploadRequest | undefined {
  const raw = record(value);
  if (!raw || typeof raw.title !== "string") {
    return undefined;
  }

  return {
    title: raw.title,
    folderName: text(raw.folder_name) ?? "",
    filesLeft: typeof raw.files_left === "number" ? raw.files_left : 0,
    bytesLeft: typeof raw.bytes_left === "number" ? raw.bytes_left : 0,
  };
}

/** What a file used to be. */
export type FileVersion = {
  id: string;
  sizeBytes: number;
  contentType: string | null;
  contentModifiedAt: string | null;
  replacedAt: string;
};

function parseFileVersion(value: unknown): FileVersion | undefined {
  const raw = record(value);
  if (!raw || typeof raw.id !== "string") {
    return undefined;
  }

  return {
    id: raw.id,
    sizeBytes: typeof raw.size_bytes === "number" ? raw.size_bytes : 0,
    contentType: text(raw.content_type),
    contentModifiedAt: text(raw.content_modified_at),
    replacedAt: text(raw.replaced_at) ?? "",
  };
}

export function parseFileVersions(value: unknown): FileVersion[] | undefined {
  if (!Array.isArray(value)) {
    return undefined;
  }

  const versions: FileVersion[] = [];
  for (const entry of value) {
    const version = parseFileVersion(entry);
    if (!version) {
      return undefined;
    }
    versions.push(version);
  }

  return versions;
}

/** A set of files that are byte-for-byte the same. */
export type DuplicateGroup = {
  sizeBytes: number;
  /** What deleting every copy but one would free. */
  reclaimableBytes: number;
  items: Item[];
};

export function parseDuplicateGroups(value: unknown): DuplicateGroup[] | undefined {
  if (!Array.isArray(value)) {
    return undefined;
  }

  const groups: DuplicateGroup[] = [];
  for (const entry of value) {
    const raw = record(entry);
    const items = raw ? parseItems(raw.items) : undefined;
    if (!raw || !items) {
      return undefined;
    }

    groups.push({
      sizeBytes: typeof raw.size_bytes === "number" ? raw.size_bytes : 0,
      reclaimableBytes: typeof raw.reclaimable_bytes === "number" ? raw.reclaimable_bytes : 0,
      items,
    });
  }

  return groups;
}

/** The private AI switch, and what the machine can actually do. */
export type AiSettings = {
  profile: "off" | "text" | "photos" | "people";
  /** Whether this server can read text out of pictures at all. */
  ocrAvailable: boolean;
  /** Whether an object model loaded, so photos can be searched by content. */
  objectsAvailable: boolean;
  /** The model file's name, when one loaded. */
  objectsModel: string | null;
  /** The most this deployment can honour, whatever was asked for. */
  supportedProfile: "off" | "text" | "photos" | "people";
  /** Pictures waiting to be read, so enabling is not a silent commitment. */
  pendingItems: number;
  /** Photos still to be looked at for what is in them. */
  objectsPending: number;
  /** Whether the operator configured a remote model for asking. */
  remoteAvailable: boolean;
  /** Whether the owner said yes to sending questions to it. */
  askRemote: boolean;
  /** Who questions go to: never the key. */
  remoteProvider: string | null;
  remoteModel: string | null;
  remoteHost: string | null;
};

function parseProfile(value: unknown): AiSettings["profile"] {
  return value === "text" || value === "photos" || value === "people" ? value : "off";
}

export function parseAiSettings(value: unknown): AiSettings | undefined {
  const raw = record(value);
  if (!raw) {
    return undefined;
  }

  return {
    profile: parseProfile(raw.profile),
    ocrAvailable: raw.ocr_available === true,
    objectsAvailable: raw.objects_available === true,
    objectsModel: text(raw.objects_model),
    supportedProfile: parseProfile(raw.supported_profile),
    pendingItems: typeof raw.pending_items === "number" ? raw.pending_items : 0,
    objectsPending: typeof raw.objects_pending === "number" ? raw.objects_pending : 0,
    remoteAvailable: raw.remote_available === true,
    askRemote: raw.ask_remote === true,
    remoteProvider: text(raw.remote_provider),
    remoteModel: text(raw.remote_model),
    remoteHost: text(raw.remote_host),
  };
}

/** A phone somebody backs photographs up from. */
export type BackupDevice = {
  id: string;
  name: string;
  /** Where its photographs land. Shown, because they are ordinary files. */
  folder: string;
  /** Null until the first backup finishes: "never" is a real answer. */
  lastBackupAt: string | null;
  photoCount: number;
};

export function parseBackupDevice(value: unknown): BackupDevice | undefined {
  const raw = record(value);
  if (!raw || typeof raw.id !== "string" || typeof raw.name !== "string") {
    return undefined;
  }

  return {
    id: raw.id,
    name: raw.name,
    folder: typeof raw.folder === "string" ? raw.folder : "",
    lastBackupAt: typeof raw.last_backup_at === "string" ? raw.last_backup_at : null,
    photoCount: typeof raw.photo_count === "number" ? raw.photo_count : 0,
  };
}

export function parseBackupDevices(value: unknown): BackupDevice[] | undefined {
  if (!Array.isArray(value)) {
    return undefined;
  }

  const devices: BackupDevice[] = [];
  for (const entry of value) {
    const device = parseBackupDevice(entry);
    if (!device) {
      return undefined;
    }
    devices.push(device);
  }

  return devices;
}

/** What a backup still has to send. */
export type BackupCheck = {
  /** Which of the files asked about are missing, counting from zero. */
  missingAt: number[];
  alreadyHere: number;
  folder: string;
};

export function parseBackupCheck(value: unknown): BackupCheck | undefined {
  const raw = record(value);
  if (!raw || !Array.isArray(raw.missing_at)) {
    return undefined;
  }
  if (!raw.missing_at.every((at) => typeof at === "number")) {
    return undefined;
  }

  return {
    missingAt: raw.missing_at as number[],
    alreadyHere: typeof raw.already_here === "number" ? raw.already_here : 0,
    folder: typeof raw.folder === "string" ? raw.folder : "",
  };
}

/** One backup of the whole server, finished or not. */
export type BackupRun = {
  state: "running" | "done" | "problems" | "failed" | "interrupted";
  startedAt: string;
  finishedAt: string | null;
  files: number;
  bytes: number;
  copiedFiles: number;
  copiedBytes: number;
  leftOut: number;
  /** Read back from the backup disk this time, and never yet. */
  checkedFiles: number;
  uncheckedFiles: number;
  problemCount: number;
  /** The first few problems, in words. */
  problems: string[];
  error: string | null;
  errorKind: string | null;
};

export type ServerBackup = {
  place: "unset" | "new" | "ready" | "missing" | "unusable";
  placeDetail: string | null;
  path: string | null;
  /** On the very disk it should protect against losing. */
  sameDisk: boolean;
  freeBytes: number | null;
  enabled: boolean;
  /** When it runs, in minutes after midnight UTC. */
  minuteUtc: number;
  keepDays: number;
  running: { phase: string; doneBytes: number; totalBytes: number } | null;
  last: BackupRun | null;
  lastGoodAt: string | null;
  kept: number;
  oldest: string | null;
};

function amount(value: unknown): number {
  return typeof value === "number" ? value : 0;
}

function oneOf<T extends string>(value: unknown, known: readonly T[], otherwise: T): T {
  return known.find((one) => one === value) ?? otherwise;
}

function parseBackupRun(value: unknown): BackupRun | null {
  const raw = record(value);
  if (!raw) {
    return null;
  }
  return {
    state: oneOf(raw.state, ["running", "done", "problems", "interrupted"], "failed"),
    startedAt: text(raw.started_at) ?? "",
    finishedAt: text(raw.finished_at),
    files: amount(raw.files),
    bytes: amount(raw.bytes),
    copiedFiles: amount(raw.copied_files),
    copiedBytes: amount(raw.copied_bytes),
    leftOut: amount(raw.left_out),
    checkedFiles: amount(raw.checked_files),
    uncheckedFiles: amount(raw.unchecked_files),
    problemCount: amount(raw.problem_count),
    problems: Array.isArray(raw.problems)
      ? raw.problems.filter((one): one is string => typeof one === "string")
      : [],
    error: text(raw.error),
    errorKind: text(raw.error_kind),
  };
}

export function parseServerBackup(value: unknown): ServerBackup | undefined {
  const raw = record(value);
  if (!raw || typeof raw.enabled !== "boolean") {
    return undefined;
  }
  const running = record(raw.running);
  return {
    place: oneOf(raw.place, ["unset", "new", "ready", "missing"], "unusable"),
    placeDetail: text(raw.place_detail),
    path: text(raw.path),
    sameDisk: raw.same_disk === true,
    freeBytes: typeof raw.free_bytes === "number" ? raw.free_bytes : null,
    enabled: raw.enabled,
    minuteUtc: amount(raw.minute_utc),
    keepDays: amount(raw.keep_days),
    running: running
      ? {
          phase: text(running.phase) ?? "",
          doneBytes: amount(running.done_bytes),
          totalBytes: amount(running.total_bytes),
        }
      : null,
    last: parseBackupRun(raw.last),
    lastGoodAt: text(raw.last_good_at),
    kept: amount(raw.kept),
    oldest: text(raw.oldest),
  };
}
