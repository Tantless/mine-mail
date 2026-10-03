import { useEffect, useState } from "react";
import { mailApi } from "../services/mailApi.js";
import { ThemedSelect } from "./ThemedSelect.jsx";
import { userFacingErrorMessage } from "../utils/userFacingError.js";

const initialPermissions = { organize: false, drafts: false, send: false };

export function McpClients({ accounts = [], enabled, client = mailApi }) {
  const [clients, setClients] = useState([]);
  const [name, setName] = useState("");
  const [accountId, setAccountId] = useState("");
  const [permissions, setPermissions] = useState(initialPermissions);
  const [attachmentImport, setAttachmentImport] = useState(false);
  const [attachmentDownload, setAttachmentDownload] = useState(false);
  const [busy, setBusy] = useState(false);
  const [ready, setReady] = useState(false);
  const [feedback, setFeedback] = useState(null);
  const selectedAccount = accounts.some((account) => account.accountId === accountId)
    ? accountId : accounts[0]?.accountId || "";
  const load = async () => {
    try {
      setClients(await client.listMcpClients());
      setReady(true);
    } catch (error) {
      setReady(false);
      setFeedback({ error: true, text: userFacingErrorMessage(error, "客户端授权读取失败，请重试") });
    }
  };
  useEffect(() => { void load(); }, [client]);

  const pair = async (event) => {
    event.preventDefault();
    if (busy || !ready || !name.trim() || !selectedAccount) return;
    setBusy(true);
    setFeedback(null);
    try {
      const result = await client.pairMcpClient({
        name: name.trim(), accountId: selectedAccount, permissions,
        attachmentImport, attachmentDownload,
      });
      if (result) {
        setName("");
        setPermissions(initialPermissions);
        setAttachmentImport(false);
        setAttachmentDownload(false);
        setFeedback({ text: "已导出连接配置。请在对应客户端配置 URL 和 Authorization 请求头；请勿分享令牌。" });
      }
    } catch (error) {
      setFeedback({ error: true, text: userFacingErrorMessage(error, "客户端配对未完成，请重试") });
    } finally {
      await load();
      setBusy(false);
    }
  };

  const revoke = async (id) => {
    if (busy) return;
    setBusy(true);
    setFeedback(null);
    try {
      await client.revokeMcpClient(id);
      await load();
      setFeedback({ text: "已撤销连接令牌和会话，新的请求将被拒绝。已开始的操作可能完成。" });
    } catch (error) {
      setFeedback({ error: true, text: userFacingErrorMessage(error, "撤销授权失败，请重试") });
    } finally { setBusy(false); }
  };

  return (
    <div className="mcp-clients">
      <p className="settings-help-copy">
        只有持有独立连接令牌的客户端可以访问。每个客户端仅能访问所选账户，默认只读。
        旧的无令牌连接需要重新配对。附件目录由系统选择器单独授权。
      </p>
      {clients.map((entry) => (
        <div key={entry.id} className="settings-preference-row">
          <span>
            <strong>{entry.name}</strong>
            <small>
              {accounts.find((account) => account.accountId === entry.accountId)?.email || "账户已断开"}
              {` · 读取${entry.permissions.organize ? "、整理邮件" : ""}${entry.permissions.drafts ? "、管理草稿" : ""}${entry.permissions.send ? "、发送邮件" : ""}`}
              {entry.attachmentImportAllowed ? " · 可导入指定目录附件" : ""}
              {entry.attachmentDownloadAllowed ? " · 可保存附件到指定目录" : ""}
            </small>
          </span>
          <button type="button" className="secondary-button" disabled={busy} onClick={() => void revoke(entry.id)}>
            撤销 {entry.name}
          </button>
        </div>
      ))}
      {!ready ? (
        <button type="button" className="secondary-button" disabled={busy} onClick={() => void load()}>重新读取授权</button>
      ) : null}
      <form onSubmit={pair} className="mcp-client-form">
        <label className="settings-preference-row">
          <span><strong>客户端名称</strong></span>
          <span className="settings-input-shell settings-input-shell--text inset-input-shell">
            <input aria-label="MCP 客户端名称" value={name} maxLength={64} onChange={(event) => setName(event.target.value)} disabled={busy || !enabled} />
          </span>
        </label>
        <ThemedSelect id="mcp-client-account" label="授权账户" value={selectedAccount}
          options={accounts.map((account) => ({ value: account.accountId, label: account.email }))}
          onValueChange={setAccountId} disabled={busy || !enabled || !accounts.length} />
        {[
          ["organize", "整理邮件", "允许更改已读、收藏、归档和移入垃圾箱。"],
          ["drafts", "管理草稿", "允许读取、创建、修改和删除草稿，不代表允许发送。"],
          ["send", "发送邮件", "允许向收件人真正发送邮件，需要同时允许管理草稿。"],
        ].map(([key, label, description]) => (
          <label className="settings-preference-row settings-preference-row--toggle" key={key}>
            <span><strong>{label}</strong><small>{description}</small></span>
            <input type="checkbox" checked={permissions[key]} disabled={busy || !enabled || (key === "send" && !permissions.drafts)}
              onChange={(event) => {
                const checked = event.target.checked;
                setPermissions((current) => ({ ...current, [key]: checked, ...(key === "drafts" && !checked ? { send: false } : {}) }));
                if (key === "drafts" && !checked) setAttachmentImport(false);
              }} />
          </label>
        ))}
        <label className="settings-preference-row settings-preference-row--toggle">
          <span><strong>导入指定目录的附件</strong><small>配对时选择允许读取的目录，需要管理草稿权限。</small></span>
          <input type="checkbox" checked={attachmentImport} disabled={busy || !enabled || !permissions.drafts} onChange={(event) => setAttachmentImport(event.target.checked)} />
        </label>
        <label className="settings-preference-row settings-preference-row--toggle">
          <span><strong>保存附件到指定目录</strong><small>配对时选择允许写入的目录，已有文件不会被覆盖。</small></span>
          <input type="checkbox" checked={attachmentDownload} disabled={busy || !enabled} onChange={(event) => setAttachmentDownload(event.target.checked)} />
        </label>
        <button type="submit" className="secondary-button" disabled={busy || !ready || !enabled || !name.trim() || !selectedAccount}>
          {busy ? "正在处理…" : "配对并导出连接配置"}
        </button>
      </form>
      {feedback ? <p role={feedback.error ? "alert" : "status"} className="settings-help-copy">{feedback.text}</p> : null}
    </div>
  );
}
