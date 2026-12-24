import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("@/components/session/session-provider", () => ({
  useCanChange: () => true,
  useActiveLibrary: () => ({ id: "lib-1", name: "Home", role: "owner", rootPath: "/srv" }),
}));

const endpoints = vi.hoisted(() => ({
  fetchTrash: vi.fn(),
  restoreItem: vi.fn(),
  deleteForever: vi.fn(),
}));
vi.mock("@/lib/api/endpoints", () => endpoints);

import TrashPage from "@/app/(app)/trash/page";
import { AskHost } from "@/components/ui/ask";

const DOWN = {
  ok: false,
  problem: { code: "dependency_unavailable", detail: "The database is unavailable." },
};
const GONE = { id: "1", name: "old.txt", path: "Papers/old.txt", kind: "file", sizeBytes: 10 };

beforeEach(() => {
  vi.clearAllMocks();
});

describe("Trash", () => {
  it("says when it could not load, and tries again on request", async () => {
    endpoints.fetchTrash.mockResolvedValueOnce(DOWN).mockResolvedValue({ ok: true, data: [] });
    const user = userEvent.setup();

    render(<TrashPage />);

    expect(await screen.findByText("The database is unavailable.")).toBeInTheDocument();
    expect(screen.queryByText("Loading the trash…")).not.toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Try again" }));

    expect(await screen.findByText("The trash is empty")).toBeInTheDocument();
  });

  it("deletes forever only after being told to twice", async () => {
    endpoints.fetchTrash.mockResolvedValue({ ok: true, data: [GONE] });
    endpoints.deleteForever.mockResolvedValue({ ok: true, data: undefined });
    const user = userEvent.setup();

    render(
      <>
        <TrashPage />
        <AskHost />
      </>,
    );

    await user.click(await screen.findByRole("button", { name: /^Delete forever/ }));
    await user.click(await screen.findByRole("button", { name: "Cancel" }));
    expect(endpoints.deleteForever).not.toHaveBeenCalled();

    await user.click(screen.getByRole("button", { name: /^Delete forever/ }));
    await user.click(await screen.findByRole("button", { name: "Delete forever" }));
    await waitFor(() => expect(endpoints.deleteForever).toHaveBeenCalledWith("1"));
  });
});
