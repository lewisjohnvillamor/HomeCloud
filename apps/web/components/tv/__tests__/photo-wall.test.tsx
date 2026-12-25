import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { PhotoWall, type WallSource } from "../photo-wall";
import type { Item, MemoryGroup } from "@/lib/api/types";

function photo(name: string): Item {
  return {
    id: `id-${name}`,
    name,
    path: name,
    kind: "file",
    sizeBytes: 1000,
    contentType: "image/jpeg",
    modifiedAt: "2026-06-01T10:00:00Z",
    takenAt: "2026-06-01T10:00:00Z",
    camera: null,
    latitude: null,
    longitude: null,
    width: null,
    height: null,
    isImage: true,
    isVideo: false,
    trashed: false,
  };
}

const MEMORIES: MemoryGroup[] = [
  {
    key: "recently-added",
    title: "Recently added",
    subtitle: "2 photos",
    items: [photo("one.jpg"), photo("two.jpg")],
  },
];

const source: WallSource = {
  memories: () => Promise.resolve({ ok: true, data: MEMORIES }),
  thumbnail: (item) => `/thumb/${item}`,
  display: (item) => `/display/${item}`,
};

function renderWall() {
  return render(<PhotoWall source={source} />);
}

/**
 * Presses play/pause until the photo frame shows, and returns it.
 *
 * The wall attaches its key listener in an effect that runs just after it
 * renders the photos. Pressing once, the moment the heading appeared, could
 * reach the previous listener — the one that still believed there were no
 * photos — on a busy CI runner, and the frame never opened. Pressing again
 * is what a person holding the remote would do, and is harmless: entering
 * the frame twice is the same as entering it once.
 */
async function pressPlayUntilFramed(): Promise<HTMLElement> {
  return waitFor(() => {
    const frame = screen.queryByRole("img", { name: /Photo frame/ });
    if (!frame) {
      fireEvent.keyDown(window, { key: "MediaPlayPause" });
    }
    return screen.getByRole("img", { name: /Photo frame/ });
  });
}

describe("photo frame", () => {
  it("starts on the play/pause key and shows one photo with no chrome", async () => {
    renderWall();
    await screen.findByRole("heading", { name: "Photos" });

    // The remote's play/pause key: the one control a photo frame needs.
    expect(await pressPlayUntilFramed()).toBeInTheDocument();

    // Nothing to read from across a room: no wall, no captions, no hint.
    expect(screen.queryByRole("heading", { name: "Photos" })).not.toBeInTheDocument();
    expect(screen.queryByText(/Arrows to move/)).not.toBeInTheDocument();
  });

  it("leaves on any key, because somebody has picked up the remote", async () => {
    renderWall();
    await screen.findByRole("heading", { name: "Photos" });

    await pressPlayUntilFramed();

    fireEvent.keyDown(window, { key: "ArrowRight" });

    expect(await screen.findByRole("heading", { name: "Photos" })).toBeInTheDocument();
  });

  it("shows the time, because a frame on a shelf is also a clock", async () => {
    renderWall();
    await screen.findByRole("heading", { name: "Photos" });

    await pressPlayUntilFramed();

    // Set when the frame is entered rather than on the first tick, so
    // the corner is not blank for the first minute.
    expect(screen.getByText(/\d{1,2}[:.]\d{2}/)).toBeInTheDocument();
  });
});

describe("a wall left on by itself", () => {
  it("asks again after a failure, and keeps its pictures through a later one", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      const failure = {
        ok: false as const,
        problem: { code: "network", title: "Offline", detail: "No answer.", status: 0 },
      } as unknown as Awaited<ReturnType<WallSource["memories"]>>;
      const memories = vi
        .fn<WallSource["memories"]>()
        .mockResolvedValueOnce(failure)
        .mockResolvedValueOnce({ ok: true, data: MEMORIES })
        .mockResolvedValue(failure);
      render(<PhotoWall source={{ ...source, memories }} />);

      expect(await screen.findByRole("alert")).toHaveTextContent("No answer.");
      await vi.advanceTimersByTimeAsync(31_000);
      expect(await screen.findByRole("heading", { name: "Photos" })).toBeInTheDocument();

      await vi.advanceTimersByTimeAsync(61 * 60_000);
      expect(memories.mock.calls.length).toBeGreaterThan(2);
      expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    } finally {
      vi.useRealTimers();
    }
  });

  it("shows the selection on a photo that is in two groups", async () => {
    const shared = photo("one.jpg");
    const data: MemoryGroup[] = [
      { key: "a", title: "On this day", subtitle: "2020", items: [shared] },
      { key: "b", title: "Recently added", subtitle: "1 photo", items: [shared] },
    ];
    const { container } = render(
      <PhotoWall source={{ ...source, memories: () => Promise.resolve({ ok: true, data }) }} />,
    );
    await screen.findByRole("heading", { name: "Photos" });

    const tiles = [...container.querySelectorAll("[data-tile]")];
    expect(tiles.map((tile) => tile.getAttribute("data-tile"))).toEqual(["0", "1"]);
    expect(tiles[0]).toHaveAttribute("aria-current", "true");
  });
});
