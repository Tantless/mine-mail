import { act, cleanup, renderHook } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { useMailBatch } from "./useMailBatch.js";
afterEach(cleanup);
const messages = [{ id: "a", displayed_role: "inbox" }, { id: "b", displayed_role: "inbox" }];
it("retains failed selections and binds undo to returned operation versions", async () => {
  const receipt = { operation_id: "operation-a", local_revision: 2 };
  const client = { batchMessageAction: vi.fn().mockResolvedValue([
    { messageId: "a", success: true, receipt }, { messageId: "b", success: false },
  ]), cancelBatchMoves: vi.fn().mockResolvedValue([false]) };
  const onUpdated = vi.fn();
  const { result } = renderHook(() => useMailBatch({ accountId: "account-a", scope: "scope-a", messages, client, onUpdated }));
  act(() => result.current.setEnabled(true));
  act(() => result.current.toggleAll());
  await act(async () => result.current.run("trash"));
  expect(client.batchMessageAction).toHaveBeenCalledWith("account-a", ["a", "b"], "trash");
  expect(result.current.selected.map((item) => item.id)).toEqual(["b"]);
  expect(result.current.feedback.text).toMatch(/1 封未完成/);
  await act(async () => result.current.undo());
  expect(client.cancelBatchMoves).toHaveBeenCalledWith("account-a", [{ operationId: "operation-a", revision: 2 }]);
  expect(result.current.feedback.text).toMatch(/已开始同步或状态已改变/);
  expect(result.current.canUndo).toBe(false);
});
it("does not leak an in-flight result or selection into another account", async () => {
  let resolve;
  const client = { batchMessageAction: vi.fn(() => new Promise((done) => { resolve = done; })) };
  const onUpdated = vi.fn();
  const { result, rerender } = renderHook(({ accountId }) => useMailBatch({ accountId, scope: accountId, messages, client, onUpdated }), { initialProps: { accountId: "first" } });
  act(() => result.current.setEnabled(true));
  act(() => result.current.toggleAll());
  let pending;
  await act(async () => { pending = result.current.run("read"); });
  rerender({ accountId: "second" });
  expect(result.current.count).toBe(0);
  await act(async () => { resolve([{ messageId: "a", success: true }]); await pending; });
  expect(result.current.feedback).toBeNull();
  expect(onUpdated.mock.calls[0][0]).toBe("first");
  rerender({ accountId: "first" });
  expect(result.current.count).toBe(0);
  expect(result.current.enabled).toBe(false);
});
it("bounds selection and preserves it when setup or persistence fails", async () => {
  const client = { batchMessageAction: vi.fn().mockRejectedValue(new Error("保存失败")) };
  const { result } = renderHook(() => useMailBatch({ accountId: "a", scope: "a", messages: Array.from({ length: 110 }, (_, id) => ({ id: String(id) })), client }));
  act(() => result.current.toggleAll());
  expect(result.current.count).toBe(100);
  await act(async () => result.current.run("read"));
  expect(result.current.count).toBe(100);
  expect(result.current.feedback.error).toBe(true);
});
