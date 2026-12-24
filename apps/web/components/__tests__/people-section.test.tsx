import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { PeopleSection } from "@/components/people/people-section";
import type { Member } from "@/lib/api/types";

const members: Member[] = [
  {
    userId: "1",
    displayName: "Ada",
    role: "owner",
    addedAt: "",
    isYou: true,
    storageLimitBytes: null,
    usedBytes: 9,
  },
  {
    userId: "2",
    displayName: "Grace",
    role: "member",
    addedAt: "",
    isYou: false,
    storageLimitBytes: 2 * 1024 ** 3,
    usedBytes: 1024 ** 3,
  },
];

const { updateMember } = vi.hoisted(() => ({
  updateMember: vi.fn(async () => ({ ok: true, data: undefined })),
}));

vi.mock("@/lib/api/endpoints", () => ({
  fetchMembers: async () => ({ ok: true, data: members }),
  fetchInvitations: async () => ({ ok: true, data: [] }),
  updateMember,
}));

afterEach(() => {
  vi.restoreAllMocks();
  updateMember.mockClear();
});

const ask = vi.hoisted(() => ({ askFor: vi.fn(), confirmThat: vi.fn() }));
vi.mock("@/components/ui/ask", () => ask);

describe("People", () => {
  it("keeps someone's storage limit when only what they may do changes", async () => {
    ask.confirmThat.mockResolvedValue(true);
    render(<PeopleSection library="lib" isOwner />);

    fireEvent.change(await screen.findByLabelText("What Grace can do"), {
      target: { value: "viewer" },
    });

    await waitFor(() =>
      expect(updateMember).toHaveBeenCalledWith("lib", "2", {
        role: "viewer",
        storageLimitBytes: 2 * 1024 ** 3,
      }),
    );
  });

  it.each([
    ["", null],
    ["0.5", 1024 ** 3 / 2],
  ])("reads a storage limit of %j", async (typed, bytes) => {
    ask.askFor.mockResolvedValue(typed);
    render(<PeopleSection library="lib" isOwner />);

    fireEvent.click(await screen.findByRole("button", { name: /^Limit/ }));

    await waitFor(() =>
      expect(updateMember).toHaveBeenCalledWith("lib", "2", {
        role: "member",
        storageLimitBytes: bytes,
      }),
    );
  });

  it("refuses a limit that is not a number instead of lifting it", async () => {
    ask.askFor.mockResolvedValue("lots");
    render(<PeopleSection library="lib" isOwner />);

    fireEvent.click(await screen.findByRole("button", { name: /^Limit/ }));

    expect(await screen.findByText("Enter a number of gigabytes, such as 50.")).toBeVisible();
    expect(updateMember).not.toHaveBeenCalled();
  });

  it("offers none of it to someone who is not the owner", async () => {
    render(<PeopleSection library="lib" isOwner={false} />);

    expect(await screen.findByText("Grace")).toBeVisible();
    expect(screen.queryByLabelText("What Grace can do")).toBeNull();
    expect(screen.queryByRole("button")).toBeNull();
  });
});
