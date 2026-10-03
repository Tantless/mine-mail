import { useEffect, useRef, useState } from "react";
import { mailApi } from "../services/mailApi.js";
import { userFacingErrorMessage } from "../utils/userFacingError.js";

const empty = { enabled: false, ids: [], feedback: null, undo: [] };

export function useMailBatch({ accountId, scope, messages, beforeAction, onUpdated, client = mailApi }) {
  const [state, setState] = useState(empty);
  const [busy, setBusy] = useState(false);
  const scopeRef = useRef(scope);
  const generationRef = useRef(0);
  const inFlight = useRef(false);
  if (scopeRef.current !== scope) {
    scopeRef.current = scope;
    generationRef.current += 1;
  }
  const generation = generationRef.current;
  useEffect(() => { setState((old) => old.scope === scope ? old : { ...empty, scope }); }, [scope]);
  const current = state.scope === scope ? state : empty;
  const candidates = messages.filter((message) => message.id && !["draft", "outbox"].includes(message.kind));
  const selected = candidates.filter((message) => current.ids.includes(message.id));
  const update = (value) => {
    if (scopeRef.current !== scope || generationRef.current !== generation) return;
    setState((old) => ({ ...(old.scope === scope ? old : empty), ...value, scope }));
  };
  const run = async (action) => {
    if (inFlight.current || !selected.length) return;
    inFlight.current = true;
    setBusy(true);
    update({ feedback: null });
    try {
      await beforeAction?.(accountId, action);
      if (scopeRef.current !== scope || generationRef.current !== generation) return;
      const result = await client.batchMessageAction(accountId, selected.map((message) => message.id), action);
      const success = result.filter((item) => item.success);
      const failed = result.filter((item) => !item.success);
      update({ ids: failed.map((item) => item.messageId), undo: success.filter((item) => item.receipt),
        feedback: { error: failed.length > 0, text: `已保存 ${success.length} 封操作${failed.length ? `，${failed.length} 封未完成，已保留选中，请检查文件夹状态后重试` : "，等待同步"}。` } });
      onUpdated?.(accountId, action, success, selected, scopeRef.current === scope && generationRef.current === generation);
    } catch (cause) {
      update({ feedback: { error: true, text: userFacingErrorMessage(cause, "批量操作未完成，选中的邮件已保留，请重试") } });
    } finally { inFlight.current = false; setBusy(false); }
  };
  const undo = async () => {
    if (inFlight.current || !current.undo.length) return;
    inFlight.current = true;
    setBusy(true);
    try {
      const results = await client.cancelBatchMoves(accountId, current.undo.map(({ receipt }) => ({ operationId: receipt.operation_id, revision: receipt.local_revision })));
      const count = results.filter(Boolean).length;
      update({ undo: [], feedback: { error: count !== results.length,
        text: `已撤销 ${count} 封移动。${count !== results.length ? "其余操作已开始同步或状态已改变，请到目标文件夹查看；可用“移到收件箱”重新整理。" : "邮件已保留在原文件夹。"}` } });
      onUpdated?.(accountId, "undo", current.undo, [], scopeRef.current === scope && generationRef.current === generation);
    } catch (cause) {
      update({ feedback: { error: true, text: userFacingErrorMessage(cause, "撤销未完成，请重试") } });
    } finally { inFlight.current = false; setBusy(false); }
  };
  return {
    enabled: current.enabled, busy, selected, count: selected.length,
    feedback: current.feedback, canUndo: current.undo.length > 0,
    allSelected: candidates.length > 0 && candidates.slice(0, 100).every((message) => current.ids.includes(message.id)),
    setEnabled: (enabled) => update({ enabled, ids: [] }),
    toggle: (id) => {
      if (busy) return;
      const ids = selected.map((message) => message.id);
      update({ ids: ids.includes(id) ? ids.filter((value) => value !== id) : [...ids, id].slice(0, 100) });
    },
    toggleAll: () => update({ ids: candidates.slice(0, 100).every((message) => current.ids.includes(message.id)) ? [] : candidates.slice(0, 100).map((message) => message.id) }),
    run, undo,
  };
}
