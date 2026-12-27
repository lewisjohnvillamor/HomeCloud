import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { FileBrowser } from "@/components/files/file-browser";
import { AskHost } from "@/components/ui/ask";
import { ToastHost } from "@/components/ui/toast";
import type { Browse, Item } from "@/lib/api/types";

const endpoints = vi.hoisted(() => ({
  browse: vi.fn(),
  createFolder: vi.fn(),
  moveItem: vi.fn(),
  copyItem: vi.fn(),
  trashItem: vi.fn(),
  restoreItem: vi.fn(),
  uploadFile: vi.fn(),
  thumbnailUrl: (id: string) => `/api/v1/items/${id}/thumbnail`,
  contentUrl: (id: string) => `/api/v1/items/${id}/content`,
}));

vi.mock("@/lib/api/endpoints", () => endpoints);

/** Opens a row's More menu and picks an action from it. */
async function chooseFromMenu(row: HTMLElement, action: string) {
  await userEvent.click(within(row).getByRole("button", { name: /^More/ }));
  await userEvent.click(within(row).getByRole("menuitem", { name: action }));
}

function file(name: string, overrides: Partial<Item> = {}): Item {
  return {
    id: `id-${name}`,
    name,
    path: name,
    kind: "file",
    sizeBytes: 1234,
    contentType: "text/plain",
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
    ...overrides,
  };
}

function listing(items: Item[], breadcrumb: Browse["breadcrumb"] = []): Browse {
  return { canChange: true, folder: null, breadcrumb, items };
}

function renderBrowser(onNavigate = vi.fn()) {
  render(
    <>
      <FileBrowser library="lib-1" path="" onNavigate={onNavigate} />
      <AskHost />
      <ToastHost />
    </>,
  );

  return onNavigate;
}

beforeEach(() => {
  window.localStorage.clear();
  endpoints.browse.mockResolvedValue({ ok: true, data: listing([]) });
});

afterEach(() => {
  vi.clearAllMocks();
});

describe("FileBrowser", () => {
  it("lists what the folder contains", async () => {
    endpoints.browse.mockResolvedValue({
      ok: true,
      data: listing([
        file("photos", { kind: "folder", id: "id-photos" }),
        file("notes.txt"),
      ]),
    });

    renderBrowser();

    const rows = await screen.findAllByRole("row");
    // One header row plus one per item.
    expect(rows).toHaveLength(3);
    expect(screen.getByRole("button", { name: "photos" })).toBeInTheDocument();
    expect(screen.getByText("1.2 kB")).toBeInTheDocument();
  });

  it("says plainly when a folder is empty rather than showing nothing", async () => {
    renderBrowser();

    expect(await screen.findByRole("heading", { name: "This folder is empty" })).toBeInTheDocument();
  });

  it("navigates into a folder from the keyboard", async () => {
    endpoints.browse.mockResolvedValue({
      ok: true,
      data: listing([file("photos", { kind: "folder", path: "photos" })]),
    });
    const onNavigate = renderBrowser();

    const folder = await screen.findByRole("button", { name: "photos" });
    folder.focus();
    await userEvent.keyboard("{Enter}");

    expect(onNavigate).toHaveBeenCalledWith("photos");
  });

  it("offers a download link for files but not folders", async () => {
    endpoints.browse.mockResolvedValue({
      ok: true,
      data: listing([file("notes.txt"), file("photos", { kind: "folder" })]),
    });

    renderBrowser();

    const links = await screen.findAllByRole("link");
    expect(links).toHaveLength(1);
    expect(links[0]).toHaveAttribute("href", "/api/v1/items/id-notes.txt/content");
    expect(links[0]).toHaveAttribute("download", "notes.txt");
  });

  it("uploads a chosen file and reloads the listing", async () => {
    endpoints.uploadFile.mockResolvedValue({ ok: true, data: file("report.txt") });
    renderBrowser();
    await screen.findByRole("heading", { name: "This folder is empty" });

    const input = screen.getByLabelText("Choose files to upload");
    await userEvent.upload(
      input,
      new File(["contents"], "report.txt", { type: "text/plain" }),
    );

    // A small file goes in one request; `sendFile` chooses that path.
    await waitFor(() =>
      expect(endpoints.uploadFile).toHaveBeenCalledWith(
        "lib-1",
        "report.txt",
        expect.any(File),
        expect.anything(),
      ),
    );
    const tray = await screen.findByRole("region", { name: "Transfers" });
    expect(tray).toHaveTextContent("1 sent");
    expect(tray).toHaveTextContent("report.txt");
    // Twice: once on mount, once after the upload.
    expect(endpoints.browse).toHaveBeenCalledTimes(2);
  });

  it("takes no second batch while the first is still sending", async () => {
    let finish: (value: unknown) => void = () => {};
    endpoints.uploadFile.mockImplementation(
      () =>
        new Promise((resolve) => {
          finish = resolve;
        }),
    );
    renderBrowser();
    await screen.findByRole("heading", { name: "This folder is empty" });

    await userEvent.upload(
      screen.getByLabelText("Choose files to upload"),
      new File(["contents"], "first.txt", { type: "text/plain" }),
    );

    const upload = screen.getByRole("button", { name: "Upload files" });
    await waitFor(() => expect(upload).toBeDisabled());

    finish({ ok: true, data: file("first.txt") });
    await waitFor(() => expect(upload).toBeEnabled());
  });

  it("reports a failed upload without losing the listing", async () => {
    endpoints.uploadFile.mockResolvedValue({
      ok: false,
      problem: { code: "payload_too_large", detail: "That file is too large." },
    });
    renderBrowser();
    await screen.findByRole("heading", { name: "This folder is empty" });

    await userEvent.upload(
      screen.getByLabelText("Choose files to upload"),
      new File(["contents"], "huge.bin"),
    );

    // The failure is reported against the file that failed, not as a
    // page-level message that does not say which one it was.
    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("1 of 1 did not send");

    const tray = screen.getByRole("region", { name: "Transfers" });
    expect(tray).toHaveTextContent("huge.bin");
    expect(tray).toHaveTextContent("That file is too large.");
  });

  it("moves an item to the trash at once, and takes it back", async () => {
    endpoints.browse.mockResolvedValue({ ok: true, data: listing([file("notes.txt")]) });
    endpoints.trashItem.mockResolvedValue({ ok: true, data: file("notes.txt", { trashed: true }) });
    endpoints.restoreItem.mockResolvedValue({ ok: true, data: file("notes.txt") });
    renderBrowser();

    const row = (await screen.findAllByRole("row"))[1];
    await chooseFromMenu(row!, "Delete");

    await waitFor(() => expect(endpoints.trashItem).toHaveBeenCalledWith("id-notes.txt"));
    await userEvent.click(await screen.findByRole("button", { name: "Undo" }));
    await waitFor(() => expect(endpoints.restoreItem).toHaveBeenCalledWith("id-notes.txt"));
  });

  it("renames within the same folder", async () => {
    endpoints.browse.mockResolvedValue({
      ok: true,
      data: listing([file("notes.txt", { path: "documents/notes.txt" })]),
    });
    endpoints.moveItem.mockResolvedValue({ ok: true, data: file("renamed.txt") });
    renderBrowser();

    const row = (await screen.findAllByRole("row"))[1];
    await chooseFromMenu(row!, "Rename");
    const name = await screen.findByLabelText("New name");
    await userEvent.clear(name);
    await userEvent.type(name, "renamed.txt{Enter}");

    await waitFor(() =>
      expect(endpoints.moveItem).toHaveBeenCalledWith("id-notes.txt", "documents/renamed.txt"),
    );
  });

  it("sorts by the column asked for, folders always first", async () => {
    endpoints.browse.mockResolvedValue({
      ok: true,
      data: listing([
        file("b10.txt", { sizeBytes: 5 }),
        file("b9.txt", { sizeBytes: 50 }),
        file("zoo", { kind: "folder" }),
      ]),
    });
    renderBrowser();
    const order = () =>
      screen.getAllByRole("checkbox").slice(1).map((box) => box.getAttribute("aria-label"));

    // Nine before ten, as a person counts.
    await screen.findByText("b9.txt");
    expect(order()).toEqual(["Select zoo", "Select b9.txt", "Select b10.txt"]);

    const size = screen.getByRole("columnheader", { name: "Size" });
    await userEvent.click(within(size).getByRole("button"));
    expect(size).toHaveAttribute("aria-sort", "descending");
    await userEvent.click(within(size).getByRole("button"));
    expect(order()).toEqual(["Select zoo", "Select b10.txt", "Select b9.txt"]);
  });

  it("moves everything ticked into the folder walked to", async () => {
    endpoints.browse.mockImplementation(async (_library: string, path: string) => ({
      ok: true,
      data: listing(
        path === ""
          ? [file("a.txt"), file("b.txt"), file("Trips", { kind: "folder", path: "Trips" })]
          : [],
      ),
    }));
    endpoints.moveItem.mockResolvedValue({ ok: true, data: file("a.txt") });
    renderBrowser();

    await userEvent.click(await screen.findByLabelText("Select a.txt"));
    await userEvent.click(screen.getByLabelText("Select b.txt"));
    await userEvent.click(screen.getByRole("button", { name: "Move" }));

    const picker = await screen.findByRole("dialog", { name: "Move 2 items to…" });
    await userEvent.click(await within(picker).findByRole("button", { name: "Trips" }));
    const here = within(picker).getByRole("button", { name: "Move here" });
    await waitFor(() => expect(here).toBeEnabled());
    await userEvent.click(here);

    await waitFor(() => expect(endpoints.moveItem).toHaveBeenCalledTimes(2));
    expect(endpoints.moveItem).toHaveBeenCalledWith("id-a.txt", "Trips/a.txt");
    expect(endpoints.moveItem).toHaveBeenCalledWith("id-b.txt", "Trips/b.txt");
    expect(await screen.findByText("Moved 2 items to “Trips”.")).toBeInTheDocument();
  });

  it("does not offer to move a folder into itself", async () => {
    endpoints.browse.mockResolvedValue({
      ok: true,
      data: listing([
        file("Trips", { kind: "folder", path: "Trips" }),
        file("Work", { kind: "folder", path: "Work" }),
      ]),
    });
    renderBrowser();

    const row = (await screen.findAllByRole("row"))[1];
    await chooseFromMenu(row!, "Move to…");

    const picker = await screen.findByRole("dialog", { name: "Move “Trips” to…" });
    expect(await within(picker).findByRole("button", { name: "Work" })).toBeInTheDocument();
    expect(within(picker).queryByRole("button", { name: "Trips" })).toBeNull();
  });

  it("opens a file in place and steps to the next with an arrow key", async () => {
    endpoints.browse.mockResolvedValue({
      ok: true,
      data: listing([
        file("Trips", { kind: "folder" }),
        file("a.jpg", { isImage: true, contentType: "image/jpeg" }),
        file("b.bin", { contentType: "application/octet-stream" }),
      ]),
    });
    renderBrowser();

    await userEvent.click(await screen.findByRole("button", { name: /^Open\s*a\.jpg/ }));
    expect(await screen.findByRole("dialog", { name: "a.jpg" })).toHaveTextContent("1 of 2");

    await userEvent.keyboard("{ArrowRight}");
    const last = await screen.findByRole("dialog", { name: "b.bin" });
    expect(last).toHaveTextContent("This kind of file cannot be shown here");
    // The end is the end; it does not go round again.
    await userEvent.keyboard("{ArrowRight}");
    expect(last).toBeInTheDocument();

    await userEvent.keyboard("{Escape}");
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });

  it("offers a retry when the listing cannot be loaded", async () => {
    endpoints.browse.mockResolvedValueOnce({
      ok: false,
      problem: { code: "dependency_unavailable", detail: "The database is not available." },
    });
    renderBrowser();

    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("The database is not available.");

    await userEvent.click(screen.getByRole("button", { name: "Try again" }));

    expect(await screen.findByRole("heading", { name: "This folder is empty" })).toBeInTheDocument();
  });

  it("does not take a path for a new name", async () => {
    endpoints.browse.mockResolvedValue({ ok: true, data: listing([file("notes.txt")]) });
    renderBrowser();

    await chooseFromMenu(await screen.findByRole("row", { name: /notes\.txt/ }), "Rename");
    const box = await screen.findByRole("textbox", { name: "New name" });
    await userEvent.clear(box);
    await userEvent.type(box, "2024/notes.txt{Enter}");

    expect(await screen.findByText(/cannot contain/)).toBeInTheDocument();
    expect(endpoints.moveItem).not.toHaveBeenCalled();
  });

  it("keeps the browser from opening files dropped during an upload", async () => {
    // Never answers, so the first one is still being sent.
    endpoints.uploadFile.mockReturnValue(new Promise(() => {}));
    renderBrowser();
    await screen.findByRole("heading", { name: "This folder is empty" });
    const dropped = (name: string) => ({
      dataTransfer: { types: ["Files"], items: [], files: [new File(["x"], name)] },
    });

    fireEvent.drop(document, dropped("one.txt"));
    await waitFor(() => expect(endpoints.uploadFile).toHaveBeenCalledTimes(1));

    // `false` is that the browser's own handling was stopped.
    expect(fireEvent.drop(document, dropped("two.txt"))).toBe(false);
    expect(await screen.findByText(/Wait for the current upload/)).toBeInTheDocument();
    expect(endpoints.uploadFile).toHaveBeenCalledTimes(1);
  });
});
