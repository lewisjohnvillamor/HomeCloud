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
    folders: null,
  },
  {
    userId: "2",
    displayName: "Grace",
    role: "member",
    addedAt: "",
    isYou: false,
    storageLimitBytes: 2 * 1024 ** 3,
    usedBytes: 1024 ** 3,
    folders: [
      { id: "f1", path: "Family/2024" },
      { id: "f2", path: "Trips" },
    ],
  },
];

const { updateMember, updateMemberFolders, createInvitation } = vi.hoisted(() => ({
  updateMemberFolders: vi.fn(async () => ({ ok: true, data: undefined })),
  createInvitation: vi.fn(async () => ({ ok: false, problem: { code: "x", detail: "no" } })),
  updateMember: vi.fn(async () => ({ ok: true, data: undefined })),
}));

vi.mock("@/lib/api/endpoints", () => ({
  fetchMembers: async () => ({ ok: true, data: members }),
  fetchInvitations: async () => ({ ok: true, data: [] }),
  updateMember,
  updateMemberFolders,
  createInvitation,
  browse: async (_library: string, path: string) => ({
    ok: true,
    data: {
      folder: path === "" ? null : { id: "f3", path, name: path, kind: "folder" },
      breadcrumb: [],
      items: path === "" ? [{ id: "f3", path: "Work", name: "Work", kind: "folder" }] : [],
      canChange: true,
    },
  }),
}));

afterEach(() => {
  vi.restoreAllMocks();
  updateMember.mockClear();
  updateMemberFolders.mockClear();
  createInvitation.mockClear();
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

  it("takes one folder away, having said what that ends", async () => {
    render(<PeopleSection library="lib" isOwner />);
    expect(await screen.findByText(/Sees only Family\/2024, Trips/)).toBeVisible();

    fireEvent.click(screen.getByRole("button", { name: /^Folders/ }));
    expect(screen.queryByText(/will see less than now/)).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: /^Remove.*Trips$/ }));
    expect(screen.getByText(/will see less than now/)).toBeVisible();
    fireEvent.click(screen.getByRole("button", { name: "Save" }));

    await waitFor(() => expect(updateMemberFolders).toHaveBeenCalledWith("lib", "2", ["f1"]));
  });

  it("does not save a choice of no folders", async () => {
    render(<PeopleSection library="lib" isOwner />);
    fireEvent.click(await screen.findByRole("button", { name: /^Folders/ }));
    fireEvent.click(screen.getByRole("button", { name: /^Remove.*Trips$/ }));
    fireEvent.click(screen.getByRole("button", { name: /^Remove.*2024$/ }));
    expect(screen.getByRole("button", { name: "Save" })).toBeDisabled();

    fireEvent.click(screen.getByLabelText("The whole library"));
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(updateMemberFolders).toHaveBeenCalledWith("lib", "2", null));
  });

  it("invites someone into one folder", async () => {
    render(<PeopleSection library="lib" isOwner />);
    fireEvent.click(await screen.findByRole("button", { name: /^Sees the whole library/ }));
    fireEvent.click(screen.getByLabelText("Only some folders"));
    fireEvent.click(screen.getByRole("button", { name: "Add a folder" }));
    // The top of the library is not one of its folders.
    expect(await screen.findByRole("button", { name: "Work" })).toBeVisible();
    expect(screen.getByRole("button", { name: "Add this folder" })).toBeDisabled();
    fireEvent.click(screen.getByRole("button", { name: "Work" }));
    await waitFor(() =>
      expect(screen.getByRole("button", { name: "Add this folder" })).toBeEnabled(),
    );
    fireEvent.click(screen.getByRole("button", { name: "Add this folder" }));
    fireEvent.click(await screen.findByRole("button", { name: "Save" }));

    expect(await screen.findByRole("button", { name: /^Sees 1 folder/ })).toBeVisible();
    fireEvent.click(screen.getByRole("button", { name: "Invite someone" }));
    await waitFor(() =>
      expect(createInvitation).toHaveBeenCalledWith("lib", 7, "member", ["f3"]),
    );
  });
});
