"use client";

import { useCallback, useMemo, useState, type ReactNode } from "react";
import { useCanChange } from "@/components/session/session-provider";
import { Button } from "@/components/ui/button";
import { askFor, confirmThat } from "@/components/ui/ask";
import { Dialog } from "@/components/ui/dialog";
import { Icon } from "@/components/ui/icon";
import { PageHeader } from "@/components/ui/page-header";
import { EmptyState, ErrorState, PendingState } from "@/components/ui/states";
import { toast } from "@/components/ui/toast";
import { Viewer } from "@/components/viewer/viewer";
import formStyles from "@/components/ui/form.module.css";
import segmented from "@/components/ui/segmented.module.css";
import {
  addFavorite,
  addToAlbum,
  createAlbum,
  createAlbumShare,
  deleteAlbum,
  fetchAlbum,
  fetchAlbums,
  fetchFavorites,
  removeFavorite,
  removeFromAlbum,
  renameAlbum,
  thumbnailUrl,
} from "@/lib/api/endpoints";
import type { ApiProblem } from "@/lib/api/problem";
import type { Album, AlbumContents, Item } from "@/lib/api/types";
import { useAsyncData } from "@/lib/hooks/use-async-data";
import { film } from "@/components/film/film";
import { PhotoGrid } from "./photo-grid";
import { PhotoTile } from "./photo-tile";
import { PlacesView } from "./places-view";
import styles from "./photo-grid.module.css";

const VIEW_LABELS = {
  timeline: "Timeline",
  albums: "Albums",
  favorites: "Favorites",
  places: "Places",
} as const;

type View = "timeline" | "albums" | "favorites" | "places";

/**
 * Photos, in the three ways people actually look at them: everything in
 * order, the sets they made themselves, and the ones they starred.
 *
 * Favorites are loaded here rather than inside each view so a star shows
 * as filled the moment it is set, wherever the picture appears.
 */
export function PhotosView({ library }: { library: string }) {
  const [view, setView] = useState<View>("timeline");
  const [openAlbum, setOpenAlbum] = useState<string | null>(null);

  const loadFavorites = useCallback(
    (signal: AbortSignal) => fetchFavorites(library, { signal }),
    [library],
  );
  const { state: favoriteState, reload: reloadFavorites } = useAsyncData<Item[]>(loadFavorites);

  const favorites = useMemo(
    () =>
      new Set(
        favoriteState.phase === "ready" ? favoriteState.data.map((item) => item.id) : [],
      ),
    [favoriteState],
  );

  const onToggleFavorite = useCallback(
    async (photo: Item) => {
      const starred = favorites.has(photo.id);
      const result = starred ? await removeFavorite(photo.id) : await addFavorite(photo.id);

      if (result.ok) {
        await reloadFavorites();
      }
    },
    [favorites, reloadFavorites],
  );

  if (openAlbum) {
    return (
      <AlbumView
        album={openAlbum}
        favorites={favorites}
        onToggleFavorite={onToggleFavorite}
        onClose={() => setOpenAlbum(null)}
      />
    );
  }

  const views = (
    <div className={segmented.group} role="tablist" aria-label="Photo views">
      {(["timeline", "albums", "favorites", "places"] as const).map((candidate) => (
        <button
          key={candidate}
          type="button"
          role="tab"
          className={segmented.option}
          aria-selected={view === candidate ? "true" : "false"}
          onClick={() => setView(candidate)}
        >
          {VIEW_LABELS[candidate]}
        </button>
      ))}
    </div>
  );

  return (
    <>
      <PageHeader title="Photos" />

      {view === "timeline" ? (
        <TimelineView
          views={views}
          library={library}
          favorites={favorites}
          onToggleFavorite={onToggleFavorite}
        />
      ) : null}

      {view === "albums" ? (
        <AlbumsView views={views} library={library} onOpen={setOpenAlbum} />
      ) : null}

      {view === "places" || view === "favorites" ? (
        <div className={styles.toolbar}>{views}</div>
      ) : null}
      {view === "places" ? <PlacesView library={library} /> : null}
      {view === "favorites" ? (
        <FavoritesView
          state={favoriteState}
          favorites={favorites}
          onToggleFavorite={onToggleFavorite}
        />
      ) : null}
    </>
  );
}

/**
 * The timeline, with a selection mode for putting pictures into an
 * album. Selection is a mode rather than always-on because the ordinary
 * thing to do with a photo is open it, not tick it.
 */
function TimelineView({
  views,
  library,
  favorites,
  onToggleFavorite,
}: {
  /** The control for choosing a view, which shares a row with ours. */
  views: ReactNode;
  library: string;
  favorites: ReadonlySet<string>;
  onToggleFavorite: (photo: Item) => void;
}) {
  const canChange = useCanChange();
  const [selecting, setSelecting] = useState(false);
  const [selected, setSelected] = useState<ReadonlySet<string>>(new Set());
  const [problem, setProblem] = useState<ApiProblem | null>(null);

  const loadAlbums = useCallback(
    (signal: AbortSignal) => fetchAlbums(library, { signal }),
    [library],
  );
  const { state: albumState, reload: reloadAlbums } = useAsyncData<Album[]>(loadAlbums);
  const albums = albumState.phase === "ready" ? albumState.data : [];

  function onToggleSelected(photo: Item) {
    setSelected((current) => {
      const next = new Set(current);
      if (!next.delete(photo.id)) {
        next.add(photo.id);
      }

      return next;
    });
  }

  async function addSelectionTo(album: string, name: string) {
    setProblem(null);

    const result = await addToAlbum(album, [...selected]);

    if (!result.ok) {
      setProblem(result.problem);
      return;
    }

    toast(`Added ${selected.size} to “${name}”.`);
    setSelected(new Set());
    setSelecting(false);
    await reloadAlbums();
  }

  async function addSelectionToNewAlbum() {
    const name = await askFor({ title: "New album", label: "Name", action: "Create album" });
    if (!name) {
      return;
    }

    const created = await createAlbum(library, name);
    if (!created.ok) {
      setProblem(created.problem);
      return;
    }

    await addSelectionTo(created.data.id, created.data.name);
  }

  return (
    <>
      {selecting ? (
        <div className={styles.bar}>
          <Button
            variant="quiet"
            onClick={() => {
              setSelecting(false);
              setSelected(new Set());
            }}
          >
            <Icon name="close" />
            Cancel
          </Button>
          <span className={styles.barNote}>
            {selected.size === 0 ? "Choose photos to add to an album." : `${selected.size} selected`}
          </span>
          <span className={styles.barActions}>
            {albums.length > 0 ? (
              <select
                className={formStyles.select}
                aria-label="Add to an album"
                disabled={selected.size === 0}
                value=""
                onChange={(event) => {
                  const album = albums.find((candidate) => candidate.id === event.target.value);
                  if (album) void addSelectionTo(album.id, album.name);
                }}
              >
                <option value="">Add to an album…</option>
                {albums.map((album) => (
                  <option key={album.id} value={album.id}>
                    {album.name}
                  </option>
                ))}
              </select>
            ) : null}
            <Button
              variant="primary"
              disabled={selected.size === 0}
              onClick={() => void addSelectionToNewAlbum()}
            >
              <Icon name="album-new" />
              Add to a new album
            </Button>
          </span>
        </div>
      ) : (
        <div className={styles.toolbar}>
          {views}
          {canChange ? (
            <Button onClick={() => setSelecting(true)}>
              <Icon name="check" />
              Select photos
            </Button>
          ) : null}
        </div>
      )}

      {problem ? <ErrorState title="That did not work" description={problem.detail} /> : null}

      <PhotoGrid
        library={library}
        selecting={selecting}
        selected={selected}
        favorites={favorites}
        onToggleSelected={onToggleSelected}
        onToggleFavorite={onToggleFavorite}
      />
    </>
  );
}

/** The albums in a library, as covers. */
function AlbumsView({
  views,
  library,
  onOpen,
}: {
  views: ReactNode;
  library: string;
  onOpen: (album: string) => void;
}) {
  const canChange = useCanChange();
  const [problem, setProblem] = useState<ApiProblem | null>(null);

  const load = useCallback(
    (signal: AbortSignal) => fetchAlbums(library, { signal }),
    [library],
  );
  const { state, reload } = useAsyncData<Album[]>(load);

  async function onCreate() {
    const name = await askFor({ title: "New album", label: "Name", action: "Create album" });
    if (!name) {
      return;
    }

    const created = await createAlbum(library, name);
    if (created.ok) {
      await reload();
    } else {
      setProblem(created.problem);
    }
  }

  return (
    <>
      <div className={styles.toolbar}>
        {views}
        {canChange ? (
          <Button variant="primary" onClick={() => void onCreate()}>
            <Icon name="album-new" />
            New album
          </Button>
        ) : null}
      </div>

      {state.phase === "loading" ? <PendingState label="Loading albums…" /> : null}
      {state.phase === "failed" ? (
        <ErrorState
          title="Albums could not be loaded"
          description={state.problem.detail}
          actionLabel="Try again"
          onAction={() => void reload({ showPending: true })}
        />
      ) : null}
      {problem ? <ErrorState title="That did not work" description={problem.detail} /> : null}

      {state.phase !== "ready" ? null : state.data.length === 0 ? (
        <EmptyState
          title="No albums yet"
          description={
            canChange
              ? "An album is a set of pictures you arrange yourself. Make one here, then add photos from the timeline."
              : "Albums made by people in this library appear here."
          }
        />
      ) : (
        <ul className={styles.albums}>
          {state.data.map((album) => (
            <li key={album.id}>
              <button
                type="button"
                className={styles.albumCard}
                onClick={() => onOpen(album.id)}
              >
                {album.coverItemId ? (
                  /* The optimizer cannot reach a private,
                     session-protected origin. */
                  // eslint-disable-next-line @next/next/no-img-element
                  <img
                    className={styles.albumCover}
                    src={thumbnailUrl(album.coverItemId, "medium")}
                    alt=""
                    loading="lazy"
                    decoding="async"
                  />
                ) : (
                  <span className={`${styles.albumCover} ${styles.albumEmptyCover}`}>Empty</span>
                )}
                <span className={styles.albumName}>{album.name}</span>
                <span className={styles.albumCount}>
                  {album.itemCount} {album.itemCount === 1 ? "photo" : "photos"}
                </span>
              </button>
            </li>
          ))}
        </ul>
      )}
    </>
  );
}

/** One album: its pictures in the order they were arranged. */
function AlbumView({
  album,
  favorites,
  onToggleFavorite,
  onClose,
}: {
  album: string;
  favorites: ReadonlySet<string>;
  onToggleFavorite: (photo: Item) => void;
  onClose: () => void;
}) {
  const canChange = useCanChange();
  const [problem, setProblem] = useState<ApiProblem | null>(null);
  const [sharing, setSharing] = useState(false);
  const [link, setLink] = useState<string | null>(null);
  const [viewing, setViewing] = useState<string | null>(null);

  const load = useCallback(
    (signal: AbortSignal) => fetchAlbum(album, { signal }),
    [album],
  );
  const { state, reload } = useAsyncData<AlbumContents>(load);

  async function onRename(current: string) {
    const name = await askFor({
      title: "Rename album",
      label: "Name",
      initial: current,
      action: "Rename",
    });
    if (!name || name === current) {
      return;
    }

    const result = await renameAlbum(album, name);
    if (result.ok) {
      await reload();
    } else {
      setProblem(result.problem);
    }
  }

  async function onDelete(name: string) {
    const sure = await confirmThat({
      title: `Delete the album “${name}”?`,
      detail: "The photos in it are kept.",
      action: "Delete album",
      danger: true,
    });
    if (!sure) {
      return;
    }

    const result = await deleteAlbum(album);
    if (result.ok) {
      onClose();
    } else {
      setProblem(result.problem);
    }
  }

  async function onShare() {
    // One link per press: a double click made two live public links, and
    // only one of them was ever shown.
    if (sharing) return;
    setSharing(true);
    setProblem(null);

    const created = await createAlbumShare(album, { expiresInDays: 30 });
    setSharing(false);
    if (!created.ok) {
      setProblem(created.problem);
      return;
    }

    const made = `${window.location.origin}/s/${created.data.token ?? ""}`;
    try {
      await navigator.clipboard.writeText(made);
      toast("Link copied.");
    } catch {
      // The dialog below still shows it; a refused clipboard is not
      // worth interrupting for.
    }

    // Shown rather than quietly copied, because this is the only time
    // the link exists: the token is never stored and cannot be shown
    // again.
    setLink(made);
  }

  async function onRemove(photo: Item) {
    const result = await removeFromAlbum(album, photo.id);
    if (result.ok) {
      await reload();
    } else {
      setProblem(result.problem);
    }
  }

  if (state.phase === "loading") {
    return <PendingState label="Loading album…" />;
  }

  if (state.phase === "failed") {
    return (
      <ErrorState
        title="This album could not be opened"
        description={state.problem.detail}
        actionLabel="Back to albums"
        onAction={onClose}
      />
    );
  }

  const { album: details, items } = state.data;

  return (
    <>
      <Button variant="quiet" className={styles.back} onClick={onClose}>
        <Icon name="back" /> All albums
      </Button>
      <PageHeader
        title={details.name}
        lead={`${items.length} ${items.length === 1 ? "photo" : "photos"}`}
      >
        {canChange ? (
          <>
            <Button variant="quiet" onClick={() => void onDelete(details.name)}>
              <Icon name="trash" />
              Delete album
            </Button>
            <Button onClick={() => void onRename(details.name)}>
              <Icon name="rename" />
              Rename
            </Button>
            <Button variant="primary" onClick={() => void onShare()} disabled={sharing}>
              <Icon name="share" />
              Share
            </Button>
          </>
        ) : null}
      </PageHeader>

      {link ? (
        <Dialog title={`Share “${details.name}”`} onClose={() => setLink(null)}>
          <p className={styles.barNote}>
            Anyone with this link can see the album, and nothing else in your library. It expires
            in 30 days and is not shown again.
          </p>
          <input
            className={formStyles.input}
            readOnly
            value={link}
            aria-label="Album link"
            onFocus={(event) => event.target.select()}
          />
        </Dialog>
      ) : null}
      {viewing ? (
        <Viewer
          items={items}
          open={viewing}
          onOpen={setViewing}
          onClose={() => setViewing(null)}
          favorites={favorites}
          onToggleFavorite={onToggleFavorite}
        />
      ) : null}

      {problem ? <ErrorState title="That did not work" description={problem.detail} /> : null}

      {items.length === 0 ? (
        <EmptyState
          title="This album is empty"
          description={
            canChange
              ? "Add photos to it from the timeline: choose Select photos, pick some, then add them here."
              : "Nothing has been added to it yet."
          }
        />
      ) : (
        <ul className={film.strip}>
          {items.map((photo, index) => (
            <PhotoTile
              key={photo.id}
              photo={photo}
              number={index + 1}
              favorite={favorites.has(photo.id)}
              onToggleFavorite={onToggleFavorite}
              onOpen={(opened) => setViewing(opened.id)}
              action={
                canChange
                  ? { label: "Remove from this album:", onAction: (item) => void onRemove(item) }
                  : undefined
              }
            />
          ))}
        </ul>
      )}
    </>
  );
}

/** The pictures this person starred. */
function FavoritesView({
  state,
  favorites,
  onToggleFavorite,
}: {
  state: ReturnType<typeof useAsyncData<Item[]>>["state"];
  favorites: ReadonlySet<string>;
  onToggleFavorite: (photo: Item) => void;
}) {
  const [viewing, setViewing] = useState<string | null>(null);

  if (state.phase === "loading") {
    return <PendingState label="Loading favorites…" />;
  }

  if (state.phase === "failed") {
    return <ErrorState title="Favorites could not be loaded" description={state.problem.detail} />;
  }

  if (state.data.length === 0) {
    return (
      <EmptyState
        title="Nothing starred yet"
        description="Star a photo in the timeline and it appears here. Favorites are yours: other people in this library have their own."
      />
    );
  }

  return (
    <>
      {viewing ? (
        <Viewer
          items={state.data}
          open={viewing}
          onOpen={setViewing}
          onClose={() => setViewing(null)}
          favorites={favorites}
          onToggleFavorite={onToggleFavorite}
        />
      ) : null}
      <ul className={film.strip}>
        {state.data.map((photo, index) => (
          <PhotoTile
            key={photo.id}
            photo={photo}
            number={index + 1}
            favorite={favorites.has(photo.id)}
            onToggleFavorite={onToggleFavorite}
            onOpen={(opened) => setViewing(opened.id)}
          />
        ))}
      </ul>
    </>
  );
}
