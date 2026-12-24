import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";

// Each section loads its own data; this test is about the page's own.
vi.mock("@/components/passkeys/passkey-section", () => ({ PasskeySection: () => null }));
vi.mock("@/components/drive/drive-section", () => ({ DriveSection: () => null }));
vi.mock("@/components/people/people-section", () => ({ PeopleSection: () => null }));
vi.mock("@/components/session/recovery-section", () => ({ RecoverySection: () => null }));
vi.mock("@/components/ai/ai-section", () => ({ AiSection: () => null }));
vi.mock("@/components/memories/hidden-memories-section", () => ({
  HiddenMemoriesSection: () => null,
}));
vi.mock("@/components/files/duplicate-section", () => ({ DuplicateSection: () => null }));
vi.mock("@/components/share/request-section", () => ({ RequestSection: () => null }));
vi.mock("@/components/tv/tv-section", () => ({ TvSection: () => null }));
vi.mock("@/components/session/session-provider", () => ({
  useSession: () => ({
    state: { phase: "signed-in", session: { displayName: "Ada" }, libraries: [] },
    signOut: vi.fn(),
  }),
  useCanChange: () => true,
  useActiveLibrary: () => ({ id: "lib-1", name: "Home", role: "owner", rootPath: "/srv" }),
}));

const endpoints = vi.hoisted(() => ({
  fetchScanStatus: vi.fn(),
  fetchTrash: vi.fn(),
  fetchSharesForLibrary: vi.fn(),
  restoreItem: vi.fn(),
  revokeShare: vi.fn(),
  startScan: vi.fn(),
}));
vi.mock("@/lib/api/endpoints", () => endpoints);

import MorePage from "@/app/(app)/more/page";

const DOWN = { ok: false, problem: { code: "dependency_unavailable", detail: "The database is unavailable." } };
const IDLE = { ok: true, data: { running: false, scanned: null, missing: null, error: null } };

beforeEach(() => {
  vi.clearAllMocks();
});

describe("More", () => {
  it("says when it could not load, and tries again on request", async () => {
    endpoints.fetchScanStatus.mockResolvedValue(IDLE);
    endpoints.fetchTrash.mockResolvedValueOnce(DOWN).mockResolvedValue({ ok: true, data: [] });
    endpoints.fetchSharesForLibrary.mockResolvedValue({ ok: true, data: [] });
    const user = userEvent.setup();

    render(<MorePage />);

    expect(await screen.findByText("The database is unavailable.")).toBeInTheDocument();
    expect(screen.queryByText("Loading the trash…")).not.toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Try again" }));

    expect(await screen.findByText("The trash is empty.")).toBeInTheDocument();
  });
});
