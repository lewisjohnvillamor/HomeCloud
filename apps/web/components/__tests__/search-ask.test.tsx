import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import SearchPage from "@/app/(app)/search/page";
import type { AiSettings } from "@/lib/api/types";

const endpoints = vi.hoisted(() => ({
  askLibrary: vi.fn(),
  searchLibrary: vi.fn(),
  fetchAiSettings: vi.fn(),
  contentUrl: (id: string) => `/content/${id}`,
  thumbnailUrl: (id: string) => `/thumb/${id}`,
}));

vi.mock("@/lib/api/endpoints", () => endpoints);
const address = vi.hoisted(() => ({ query: "", replace: vi.fn() }));
vi.mock("next/navigation", () => ({
  useRouter: () => ({ replace: address.replace }),
  useSearchParams: () => new URLSearchParams(address.query),
}));
vi.mock("@/components/session/session-provider", () => ({
  useActiveLibrary: () => ({ id: "lib-1", name: "Home" }),
}));

const SETTINGS: AiSettings = {
  profile: "text",
  ocrAvailable: true,
  objectsAvailable: false,
  objectsModel: null,
  supportedProfile: "text",
  pendingItems: 0,
  objectsPending: 0,
  remoteAvailable: true,
  askRemote: true,
  remoteProvider: "Anthropic",
  remoteModel: "claude-opus-5-5",
  remoteHost: "api.anthropic.com",
};

const PHOTO = {
  id: "item-1",
  name: "IMG_dog_beach.jpg",
  path: "trip/IMG_dog_beach.jpg",
  kind: "file" as const,
  sizeBytes: 1000,
  isImage: true,
  isVideo: false,
  matched: "objects" as const,
  snippet: null,
  objects: ["dog"],
};

beforeEach(() => {
  vi.clearAllMocks();
  address.query = "";
  address.replace.mockReset();
  endpoints.fetchAiSettings.mockResolvedValue({ ok: true, data: SETTINGS });
});

describe("asking the library", () => {
  it("is not offered when the owner has not turned it on", async () => {
    endpoints.fetchAiSettings.mockResolvedValue({
      ok: true,
      data: { ...SETTINGS, askRemote: false },
    });
    render(<SearchPage />);

    await screen.findByRole("button", { name: "Search" });
    expect(screen.queryByRole("button", { name: "Ask" })).toBeNull();
  });

  it("says where the question goes, and shows what it was understood as", async () => {
    endpoints.askLibrary.mockResolvedValue({
      ok: true,
      data: {
        understood: { words: "dog", kind: "photos", from: "2026-06-01", to: "2026-08-31" },
        results: [PHOTO],
      },
    });
    const user = userEvent.setup();
    render(<SearchPage />);

    await user.click(await screen.findByRole("button", { name: "Ask" }));
    expect(screen.getByText(/only your question, is sent to Anthropic at api\.anthropic\.com/)).toBeTruthy();

    await user.type(screen.getByLabelText("Ask your library"), "photos of the dog last summer");
    await user.click(screen.getAllByRole("button", { name: "Ask" })[1]!);

    expect(endpoints.askLibrary).toHaveBeenCalledWith("lib-1", "photos of the dog last summer", expect.anything());
    const status = await screen.findByRole("status");
    expect(status.textContent).toContain("Photos");
    expect(status.textContent).toContain("“dog”");
    expect(status.textContent).toMatch(/2026.*2026/);
    expect(screen.getByRole("link", { name: /^Download\s*IMG_dog_beach\.jpg$/ })).toBeTruthy();
  });

  it("offers ordinary search when the remote model fails", async () => {
    endpoints.askLibrary.mockResolvedValue({
      ok: false,
      problem: { code: "dependency_unavailable", detail: "The remote model could not be reached." },
    });
    endpoints.searchLibrary.mockResolvedValue({ ok: true, data: [PHOTO] });
    const user = userEvent.setup();
    render(<SearchPage />);

    await user.click(await screen.findByRole("button", { name: "Ask" }));
    await user.type(screen.getByLabelText("Ask your library"), "dog");
    await user.click(screen.getAllByRole("button", { name: "Ask" })[1]!);

    await user.click(await screen.findByRole("button", { name: "Search for these words instead" }));

    expect(endpoints.searchLibrary).toHaveBeenCalledWith("lib-1", "dog", expect.anything());
    expect(await screen.findByRole("link", { name: /^Download\s*IMG_dog_beach\.jpg$/ })).toBeTruthy();
  });

  it("shows the last search typed, not the slowest one to answer", async () => {
    let answerSlowQuestion: (value: unknown) => void = () => {};
    endpoints.askLibrary.mockImplementation(
      () =>
        new Promise((resolve) => {
          answerSlowQuestion = resolve;
        }),
    );
    endpoints.searchLibrary.mockResolvedValue({
      ok: true,
      data: [{ ...PHOTO, id: "item-2", name: "invoice.pdf", path: "invoice.pdf", isImage: false }],
    });
    // As the router does: a new address, and the page drawn for it.
    let redraw = () => {};
    address.replace.mockImplementation((to: string) => {
      address.query = to.split("?")[1] ?? "";
      redraw();
    });
    const user = userEvent.setup();
    const { rerender } = render(<SearchPage key="before" />);
    redraw = () => rerender(<SearchPage key="after" />);

    await user.click(await screen.findByRole("button", { name: "Ask" }));
    await user.type(screen.getByLabelText("Ask your library"), "dog photos last summer");
    await user.click(screen.getAllByRole("button", { name: "Ask" })[1]!);

    await user.click(screen.getAllByRole("button", { name: "Search" })[0]!);
    await user.clear(screen.getByLabelText("Search your library"));
    await user.type(screen.getByLabelText("Search your library"), "invoice");
    await user.click(screen.getAllByRole("button", { name: "Search" })[1]!);
    expect(await screen.findByRole("link", { name: /^Download\s*invoice\.pdf$/ })).toBeTruthy();

    // The question answers only now, after the search it was replaced by.
    await act(async () => {
      answerSlowQuestion({
        ok: true,
        data: { understood: { words: "dog", kind: "photos", from: null, to: null }, results: [PHOTO] },
      });
    });

    expect(screen.getByRole("link", { name: /^Download\s*invoice\.pdf$/ })).toBeTruthy();
    expect(screen.queryByRole("link", { name: /IMG_dog_beach/ })).toBeNull();
  });

  it("searches for what the address says, and puts what is typed there", async () => {
    address.query = "q=dog";
    endpoints.searchLibrary.mockResolvedValue({ ok: true, data: [PHOTO] });
    const user = userEvent.setup();
    render(<SearchPage />);

    await waitFor(() =>
      expect(endpoints.searchLibrary).toHaveBeenCalledWith("lib-1", "dog", expect.anything()),
    );
    const box = screen.getByLabelText("Search your library");
    expect(box).toHaveValue("dog");

    await user.clear(box);
    await user.type(box, "cat & mouse{Enter}");
    expect(address.replace).toHaveBeenCalledWith("/search?q=cat%20%26%20mouse");
  });
});
