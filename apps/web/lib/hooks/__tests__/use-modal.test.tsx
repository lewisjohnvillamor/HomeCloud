import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useRef, useState } from "react";
import { describe, expect, it } from "vitest";
import { useModal } from "@/lib/hooks/use-modal";

function Dialog({ onClose }: { onClose: () => void }) {
  const panel = useRef<HTMLDivElement>(null);
  const close = useRef<HTMLButtonElement>(null);
  useModal(panel, close, onClose);
  return (
    <div role="dialog" aria-modal="true" ref={panel}>
      <button ref={close} onClick={onClose}>
        Close
      </button>
      <input aria-label="Password" />
      <button>Create link</button>
    </div>
  );
}

function Page() {
  const [open, setOpen] = useState(false);
  return (
    <>
      <button onClick={() => setOpen(true)}>Share report.pdf</button>
      <button>Something behind the dialog</button>
      {open ? <Dialog onClose={() => setOpen(false)} /> : null}
    </>
  );
}

describe("useModal", () => {
  it("keeps Tab inside the dialog and returns focus to what opened it", async () => {
    const user = userEvent.setup();
    render(<Page />);

    const opener = screen.getByRole("button", { name: "Share report.pdf" });
    await user.click(opener);
    expect(screen.getByRole("button", { name: "Close" })).toHaveFocus();

    await user.tab();
    await user.tab();
    expect(screen.getByRole("button", { name: "Create link" })).toHaveFocus();
    // Past the last control, round to the first, never to the page.
    await user.tab();
    expect(screen.getByRole("button", { name: "Close" })).toHaveFocus();
    await user.tab({ shift: true });
    expect(screen.getByRole("button", { name: "Create link" })).toHaveFocus();

    await user.keyboard("{Escape}");
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(opener).toHaveFocus();
  });
});
