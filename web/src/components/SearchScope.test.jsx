import { act, cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { SearchScope } from "./SearchScope.jsx";
afterEach(cleanup);
const props = { accountId: "account-a", accountLabel: "a@example.test", folder: "inbox", folderLabel: "收件箱", online: true };
describe("SearchScope", () => {
  it("shows coverage, advances only on explicit clicks, and retains cursor on failure", async () => {
    const client = { indexMailboxBodies: vi.fn()
      .mockResolvedValueOnce({ fetched: 10, alreadyCached: 10, nextCursor: "page-2", complete: false })
      .mockRejectedValueOnce(new Error("离线"))
      .mockResolvedValueOnce({ fetched: 2, alreadyCached: 0, complete: true }) };
    const onIndexed = vi.fn();
    render(<SearchScope {...props} client={client} onIndexed={onIndexed} />);
    expect(screen.getByText(/a@example.test · 收件箱/)).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: /补充正文索引/ }));
    expect(client.indexMailboxBodies).toHaveBeenCalledTimes(1);
    await userEvent.click(screen.getByRole("button", { name: "继续补充下一批" }));
    expect(screen.getByRole("alert")).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "重试补充正文" }));
    expect(client.indexMailboxBodies.mock.calls).toEqual([
      ["account-a", "inbox", null], ["account-a", "inbox", "page-2"], ["account-a", "inbox", "page-2"],
    ]);
    expect(screen.getByRole("button", { name: "本轮补充完成" }).disabled).toBe(true);
    expect(onIndexed).toHaveBeenCalledTimes(3);
  });
  it("does not refresh a different account view after unmount", async () => {
    let resolve;
    const client = { indexMailboxBodies: vi.fn(() => new Promise((done) => { resolve = done; })) };
    const onIndexed = vi.fn();
    const view = render(<SearchScope {...props} client={client} onIndexed={onIndexed} />);
    await userEvent.click(screen.getByRole("button"));
    view.unmount();
    await act(async () => resolve({ fetched: 1, complete: true }));
    expect(onIndexed).not.toHaveBeenCalled();
  });
  it("disables network hydration offline and omits it for aggregate folders", () => {
    const view = render(<SearchScope {...props} online={false} />);
    expect(screen.getByRole("button").disabled).toBe(true);
    view.rerender(<SearchScope {...props} folder="starred" />);
    expect(screen.queryByRole("button")).toBeNull();
  });
});
