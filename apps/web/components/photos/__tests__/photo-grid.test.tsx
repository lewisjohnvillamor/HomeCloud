import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { PhotoGrid } from "@/components/photos/photo-grid";
import type { Item } from "@/lib/api/types";

const endpoints = vi.hoisted(() => ({
  PHOTO_PAGE_SIZE: 500,
  fetchPhotos: vi.fn(),
  contentUrl: (id: string) => `/content/${id}`,
  thumbnailUrl: (id: string) => `/thumb/${id}`,
}));

vi.mock("@/lib/api/endpoints", () => endpoints);

function media(name: string, overrides: Partial<Item> = {}): Item {
  return {
    id: `id-${name}`,
    name,
    path: name,
    kind: "file",
    sizeBytes: 1000,
    contentType: "image/png",
    modifiedAt: "2026-03-04T10:00:00Z",
    latitude: null,
    longitude: null,
    width: null,
    height: null,
    takenAt: null,
    camera: null,
    isImage: true,
    isVideo: false,
    trashed: false,
    ...overrides,
  };
}

afterEach(() => vi.clearAllMocks());

describe("PhotoGrid", () => {
  it("counts photos and videos separately rather than calling everything a photo", async () => {
    endpoints.fetchPhotos.mockResolvedValue({
      ok: true,
      data: [
        media("beach.png"),
        media("clip.mp4", { isImage: false, isVideo: true, contentType: "video/mp4" }),
      ],
    });

    render(<PhotoGrid library="lib-1" />);

    expect(await screen.findByText("1 photo · 1 video")).toBeInTheDocument();
  });

  it("marks a video so it does not look like a still", async () => {
    endpoints.fetchPhotos.mockResolvedValue({
      ok: true,
      data: [media("clip.mp4", { isImage: false, isVideo: true, contentType: "video/mp4" })],
    });

    render(<PhotoGrid library="lib-1" />);

    expect(await screen.findByText("Video · clip.mp4")).toBeInTheDocument();
  });

  it("groups by the month a photo was taken", async () => {
    endpoints.fetchPhotos.mockResolvedValue({
      ok: true,
      data: [
        media("march.png", { modifiedAt: "2026-03-04T10:00:00Z" }),
        media("april.png", { modifiedAt: "2026-04-04T10:00:00Z" }),
      ],
    });

    render(<PhotoGrid library="lib-1" />);

    const headings = await screen.findAllByRole("heading", { level: 2 });
    // Newest month first.
    expect(headings[0]).toHaveTextContent("April 2026");
    expect(headings[1]).toHaveTextContent("March 2026");
  });

  it("puts a photo under the month the camera says, not the month the file was copied", async () => {
    endpoints.fetchPhotos.mockResolvedValue({
      ok: true,
      data: [
        // Copied to a new disk today; taken years ago.
        media("wedding.jpg", {
          modifiedAt: "2026-03-04T10:00:00Z",
          takenAt: "2019-07-04T12:30:00Z",
        }),
      ],
    });

    render(<PhotoGrid library="lib-1" />);

    const headings = await screen.findAllByRole("heading", { level: 2 });
    expect(headings[0]).toHaveTextContent("July 2019");
  });

  it("falls back to the file date for a photo that never said", async () => {
    endpoints.fetchPhotos.mockResolvedValue({
      ok: true,
      data: [media("scan.png", { modifiedAt: "2026-03-04T10:00:00Z", takenAt: null })],
    });

    render(<PhotoGrid library="lib-1" />);

    const headings = await screen.findAllByRole("heading", { level: 2 });
    expect(headings[0]).toHaveTextContent("March 2026");
  });

  it("says plainly when there is nothing to show", async () => {
    endpoints.fetchPhotos.mockResolvedValue({ ok: true, data: [] });

    render(<PhotoGrid library="lib-1" />);

    expect(await screen.findByRole("heading", { name: "No photos yet" })).toBeInTheDocument();
  });

  it("goes on past the first page of a large library", async () => {
    // The server pages the timeline. Asking once showed the newest page
    // and nothing older, and counted "500 photos" in a library of 5,000.
    const page = (from: number, count: number) =>
      Array.from({ length: count }, (_, index) => media(`IMG_${from + index}.png`));
    endpoints.fetchPhotos.mockImplementation(
      async (_library: string, { offset = 0 }: { offset?: number } = {}) => ({
        ok: true,
        data: offset === 0 ? page(0, 500) : offset === 500 ? page(500, 3) : [],
      }),
    );
    const user = userEvent.setup();

    render(<PhotoGrid library="lib-1" />);

    expect(await screen.findByText("500 photos so far")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Show more photos" }));

    expect(await screen.findByText("503 photos")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Show more photos" })).not.toBeInTheDocument();
    expect(endpoints.fetchPhotos).toHaveBeenLastCalledWith("lib-1", { limit: 500, offset: 500 });
  });

  it("dates a photo by the camera, wherever it is looked at from", async () => {
    const zone = process.env.TZ;
    process.env.TZ = "America/Los_Angeles";
    try {
      endpoints.fetchPhotos.mockResolvedValue({
        ok: true,
        data: [media("new-year.png", { takenAt: "2026-01-01T00:30:00Z" })],
      });
      render(<PhotoGrid library="lib-1" />);

      expect(await screen.findByRole("heading", { name: /January 2026/ })).toBeInTheDocument();
    } finally {
      process.env.TZ = zone;
    }
  });

  it("does not ask over and over when the next page fails", async () => {
    // Reports at once on every observe, as a browser does.
    vi.stubGlobal(
      "IntersectionObserver",
      class {
        constructor(private readonly tell: (entries: { isIntersecting: boolean }[]) => void) {}
        observe() {
          setTimeout(() => this.tell([{ isIntersecting: true }]), 0);
        }
        disconnect() {}
      },
    );
    try {
      endpoints.fetchPhotos
        .mockResolvedValueOnce({
          ok: true,
          data: Array.from({ length: 500 }, (_, at) => media(`${at}.png`)),
        })
        .mockResolvedValue({ ok: false, problem: { detail: "No answer." } });
      render(<PhotoGrid library="lib-1" />);

      expect(await screen.findByText(/No answer\./, {}, { timeout: 10_000 })).toBeInTheDocument();
      await new Promise((resolve) => setTimeout(resolve, 200));
      expect(endpoints.fetchPhotos).toHaveBeenCalledTimes(2);
    } finally {
      vi.unstubAllGlobals();
    }
  });
});

