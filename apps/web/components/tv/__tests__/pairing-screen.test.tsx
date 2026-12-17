import { act, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const endpoints = vi.hoisted(() => ({
  startPairing: vi.fn(),
  pollPairing: vi.fn(),
}));
vi.mock("@/lib/api/endpoints", () => endpoints);
vi.mock("qrcode", () => ({ default: { toDataURL: () => Promise.resolve("data:image/png;base64,") } }));

import { PairingScreen } from "@/components/tv/pairing-screen";

const DOWN = { ok: false, problem: { code: "network", detail: "The server could not be reached." } };
const OPENED = {
  ok: true,
  data: { code: "ABCD-EFGH", pollToken: "poll", expiresAt: "2099-01-01T00:00:00Z" },
};

beforeEach(() => {
  vi.useFakeTimers();
  vi.clearAllMocks();
});
afterEach(() => vi.useRealTimers());

describe("PairingScreen", () => {
  it("keeps trying when the television starts before the server", async () => {
    // Nobody can reload a page with a remote that has four arrows. It
    // said "cannot reach the server" until the set was turned off.
    endpoints.startPairing.mockResolvedValueOnce(DOWN).mockResolvedValue(OPENED);
    endpoints.pollPairing.mockResolvedValue({ ok: true, data: { status: "pending" } });

    render(<PairingScreen onPaired={() => {}} />);
    await act(async () => {});
    expect(screen.getByText("This screen cannot reach the server")).toBeInTheDocument();
    expect(screen.getByText(/Trying again/)).toBeInTheDocument();

    await act(async () => {
      await vi.advanceTimersByTimeAsync(30_000);
    });

    expect(screen.getByText("ABCD-EFGH")).toBeInTheDocument();
  });

  it("keeps the code on screen through a dropped check", async () => {
    endpoints.startPairing.mockResolvedValue(OPENED);
    endpoints.pollPairing
      .mockResolvedValueOnce(DOWN)
      .mockResolvedValue({ ok: true, data: { status: "pending" } });

    render(<PairingScreen onPaired={() => {}} />);
    await act(async () => {
      await vi.advanceTimersByTimeAsync(10_000);
    });

    // A blip is not a reason to throw away a code someone may be typing.
    expect(endpoints.startPairing).toHaveBeenCalledTimes(1);
    expect(screen.getByText("ABCD-EFGH")).toBeInTheDocument();
  });
});
