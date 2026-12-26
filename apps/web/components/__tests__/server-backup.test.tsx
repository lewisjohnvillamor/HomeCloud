import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { BackupNotice } from "@/components/backup/backup-notice";
import { ServerBackupSection } from "@/components/backup/server-backup-section";
import type { BackupRun, ServerBackup } from "@/lib/api/types";

const endpoints = vi.hoisted(() => ({
  fetchServerBackup: vi.fn(),
  startServerBackup: vi.fn(),
  updateServerBackup: vi.fn(),
}));
vi.mock("@/lib/api/endpoints", () => endpoints);
const ask = vi.hoisted(() => ({ askFor: vi.fn(), confirmThat: vi.fn() }));
vi.mock("@/components/ui/ask", () => ask);

const RUN: BackupRun = {
  state: "done",
  startedAt: "2026-12-26T03:00:00Z",
  finishedAt: "2026-12-26T03:10:00Z",
  files: 1200,
  bytes: 5_000_000,
  copiedFiles: 3,
  copiedBytes: 1000,
  leftOut: 0,
  checkedFiles: 3,
  uncheckedFiles: 0,
  problemCount: 0,
  problems: [],
  error: null,
  errorKind: null,
};

function showing(change: Partial<ServerBackup>) {
  const data: ServerBackup = {
    place: "ready",
    placeDetail: null,
    path: "/backup",
    sameDisk: false,
    freeBytes: 1_000_000_000,
    enabled: true,
    minuteUtc: 180,
    keepDays: 30,
    running: null,
    last: RUN,
    lastGoodAt: RUN.finishedAt,
    kept: 1,
    oldest: RUN.startedAt,
    ...change,
  };
  const answer = { ok: true, data };
  endpoints.fetchServerBackup.mockResolvedValue(answer);
  endpoints.startServerBackup.mockResolvedValue(answer);
  endpoints.updateServerBackup.mockResolvedValue(answer);
}

afterEach(() => vi.clearAllMocks());

describe("Server backup", () => {
  it("says backed up only of a backup that was checked", async () => {
    showing({
      last: { ...RUN, state: "problems", problemCount: 25, problems: ["a.txt: damaged"] },
      lastGoodAt: null,
    });
    render(<ServerBackupSection />);

    expect(await screen.findByText(/no backup without problems/)).toBeInTheDocument();
    expect(screen.queryByText(/Backed up and checked/)).toBeNull();
    expect(screen.getByText("a.txt: damaged")).toBeInTheDocument();
    expect(screen.getByText("and 24 more")).toBeInTheDocument();
  });

  it("says what has not been read back yet", async () => {
    showing({ last: { ...RUN, uncheckedFiles: 900 } });
    render(<ServerBackupSection />);

    expect(await screen.findByText(/900 files are still to be read back/)).toBeInTheDocument();
  });

  it("warns that a backup on the same disk goes with the disk", async () => {
    showing({ sameDisk: true });
    render(<ServerBackupSection />);

    expect(await screen.findByText(/not if you lose the disk/)).toBeInTheDocument();
  });

  it("starts the first backup when it is turned on", async () => {
    showing({ enabled: false, last: null, lastGoodAt: null, place: "new" });
    render(<ServerBackupSection />);

    fireEvent.click(await screen.findByRole("button", { name: "Turn on daily backup" }));

    await waitFor(() => expect(endpoints.startServerBackup).toHaveBeenCalled());
    expect(endpoints.updateServerBackup).toHaveBeenCalledWith(
      expect.objectContaining({ enabled: true }),
    );
  });

  it("asks before starting over where a backup used to be", async () => {
    showing({ place: "missing", placeDetail: "The backup that was here is gone." });
    ask.confirmThat.mockResolvedValueOnce(false).mockResolvedValueOnce(true);
    render(<ServerBackupSection />);

    const start = await screen.findByRole("button", { name: "Start a new backup here" });
    fireEvent.click(start);
    await waitFor(() => expect(ask.confirmThat).toHaveBeenCalledTimes(1));
    expect(endpoints.startServerBackup).not.toHaveBeenCalled();

    fireEvent.click(start);
    await waitFor(() =>
      expect(endpoints.startServerBackup).toHaveBeenCalledWith({ startOver: true }),
    );
  });
});

describe("The notice on Home", () => {
  it("is there when the backup has stopped working", async () => {
    showing({ last: { ...RUN, state: "failed" }, lastGoodAt: "2020-01-01T00:00:00Z" });
    render(<BackupNotice />);

    expect(await screen.findByRole("link", { name: "See what is wrong" })).toBeInTheDocument();
  });

  it("is not there when all is well, or nobody asked for a backup", async () => {
    for (const change of [{ lastGoodAt: new Date().toISOString() }, { enabled: false }]) {
      showing(change);
      const { container, unmount } = render(<BackupNotice />);
      await waitFor(() => expect(endpoints.fetchServerBackup).toHaveBeenCalled());
      expect(container).toBeEmptyDOMElement();
      unmount();
    }
  });
});
