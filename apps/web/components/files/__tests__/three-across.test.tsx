import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { FileBrowser } from "@/components/files/file-browser";
import type { Item } from "@/lib/api/types";

const endpoints = vi.hoisted(() => ({
  browse: vi.fn(),
  thumbnailUrl: (id: string) => `/api/v1/items/${id}/thumbnail`,
  contentUrl: (id: string) => `/api/v1/items/${id}/content`,
}));

vi.mock("@/lib/api/endpoints", () => endpoints);

function item(path: string, kind: Item["kind"]): Item {
  return {
    id: `id-${path}`,
    name: path.split("/").at(-1) ?? path,
    path,
    kind,
    sizeBytes: 1234,
    contentType: kind === "folder" ? null : "text/plain",
    modifiedAt: "2026-03-04T10:00:00Z",
    latitude: null,
    longitude: null,
    width: null,
    height: null,
    takenAt: null,
    camera: null,
    isImage: false,
    isVideo: false,
    trashed: false,
  };
}

const LIBRARY: Record<string, Item[]> = {
  "": [item("Trips", "folder"), item("Work", "folder")],
  Trips: [item("Trips/Oslo", "folder"), item("Trips/plan.txt", "file")],
};

const onNavigate = vi.fn();

async function openTrips() {
  render(<FileBrowser library="lib-1" path="Trips" onNavigate={onNavigate} />);
  await screen.findByRole("table");
}

beforeEach(() => {
  window.localStorage.clear();
  vi.stubGlobal("matchMedia", () => ({
    matches: true,
    addEventListener: vi.fn(),
    removeEventListener: vi.fn(),
  }));
  endpoints.browse.mockImplementation(async (_library: string, path: string) => ({
    ok: true,
    data: {
      folder: path === "" ? null : item(path, "folder"),
      breadcrumb: [],
      canChange: true,
      items: LIBRARY[path] ?? [],
    },
  }));
});

afterEach(() => {
  vi.unstubAllGlobals();
  vi.clearAllMocks();
});

describe("Files on a wide screen", () => {
  it("shows where the open folder is, and goes to the ones around it", async () => {
    await openTrips();
    const folders = screen.getByRole("navigation", { name: "Folders" });

    const work = await within(folders).findByRole("button", { name: "Work" });
    expect(
      within(folders)
        .getAllByRole("button")
        .map((button) => button.textContent),
    ).toEqual(["Files", "Trips", "Oslo", "Work"]);
    expect(within(folders).getByRole("button", { name: "Trips" })).toHaveAttribute(
      "aria-current",
      "true",
    );

    await userEvent.click(work);
    expect(onNavigate).toHaveBeenCalledWith("Work");
  });

  it("goes into a folder without taking the last one's contents for its own", async () => {
    const files = (path: string) => (
      <FileBrowser library="lib-1" path={path} onNavigate={onNavigate} />
    );
    const { rerender } = render(files(""));
    await screen.findByRole("table");

    rerender(files("Trips"));

    const folders = screen.getByRole("navigation", { name: "Folders" });
    expect(await within(folders).findByRole("button", { name: "Oslo" })).toBeInTheDocument();
    expect(within(folders).getAllByRole("button", { name: "Trips" })).toHaveLength(1);
  });

  it("looks at a file beside the list first, and opens it the second time", async () => {
    await openTrips();
    const beside = screen.getByRole("complementary", { name: "Preview" });
    const plan = within(screen.getByRole("table")).getByRole("button", { name: /^Open ?plan\.txt/ });

    await userEvent.click(plan);
    expect(within(beside).getByRole("heading", { name: "plan.txt" })).toBeInTheDocument();
    expect(within(beside).getByText("Trips/plan.txt")).toBeInTheDocument();
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();

    await userEvent.click(plan);
    await waitFor(() => expect(screen.getByRole("dialog")).toBeInTheDocument());
  });
});
