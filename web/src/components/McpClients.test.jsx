import { cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, it, vi } from "vitest";
import { McpClients } from "./McpClients.jsx";

afterEach(cleanup);
const accounts = [{ accountId: "account-a", email: "a@example.invalid" }];

it("pairs read-only with a single explicit account and no file authority", async () => {
  const user = userEvent.setup();
  const client = { listMcpClients: vi.fn().mockResolvedValue([]), pairMcpClient: vi.fn().mockResolvedValue({ id: "paired" }) };
  render(<McpClients accounts={accounts} enabled client={client} />);
  await user.type(screen.getByLabelText("MCP 客户端名称"), "Personal agent");
  await user.click(screen.getByRole("button", { name: "配对并导出连接配置" }));
  expect(client.pairMcpClient).toHaveBeenCalledWith({
    name: "Personal agent", accountId: "account-a", permissions: { organize: false, drafts: false, send: false },
    attachmentImport: false, attachmentDownload: false,
  });
  expect(screen.getByRole("status").textContent).toContain("已导出连接配置");
});

it("removes sending and file-import consent when draft permission is unchecked", async () => {
  const user = userEvent.setup();
  render(<McpClients accounts={accounts} enabled client={{ listMcpClients: vi.fn().mockResolvedValue([]) }} />);
  await user.click(screen.getByRole("checkbox", { name: /^管理草稿/ }));
  await user.click(screen.getByRole("checkbox", { name: /^发送邮件/ }));
  await user.click(screen.getByRole("checkbox", { name: /^导入指定目录/ }));
  await user.click(screen.getByRole("checkbox", { name: /^管理草稿/ }));
  expect(screen.getByRole("checkbox", { name: /^发送邮件/ }).checked).toBe(false);
  expect(screen.getByRole("checkbox", { name: /^导入指定目录/ }).checked).toBe(false);
});

it("preserves the form on export cancellation and reports revoke failures", async () => {
  const user = userEvent.setup();
  const entry = { id: "paired", name: "Agent", accountId: "account-a", permissions: {} };
  const client = {
    listMcpClients: vi.fn().mockResolvedValue([entry]),
    pairMcpClient: vi.fn().mockResolvedValue(null),
    revokeMcpClient: vi.fn().mockRejectedValue(new Error("撤销授权失败，请重试")),
  };
  render(<McpClients accounts={accounts} enabled client={client} />);
  await user.type(screen.getByLabelText("MCP 客户端名称"), "Another");
  await user.click(screen.getByRole("button", { name: "配对并导出连接配置" }));
  expect(screen.getByLabelText("MCP 客户端名称").value).toBe("Another");
  expect(screen.queryByText(/已导出连接配置/)).toBeNull();
  await user.click(screen.getByRole("button", { name: "撤销 Agent" }));
  await waitFor(() => expect(screen.getByRole("alert").textContent).toContain("撤销授权失败"));
  expect(screen.getByRole("button", { name: "撤销 Agent" })).toBeTruthy();
});
