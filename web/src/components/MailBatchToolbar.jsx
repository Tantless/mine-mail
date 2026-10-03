export function MailBatchToolbar({ batch }) {
  if (!batch) return null;
  const roles = batch.selected.map((message) => message.displayed_role || message.mailbox_role || message.role || "inbox");
  return <div className="mail-batch-toolbar">
    {batch.enabled ? <>
      <label><input type="checkbox" checked={batch.allSelected} disabled={batch.busy} onChange={batch.toggleAll} />选择已加载邮件（最多 100 封）</label>
      <span>已选 {batch.count} 封</span>
      {[
        ["read", "标为已读", true], ["unread", "标为未读", true],
        ["archive", "归档", roles.every((role) => ["inbox", "sent"].includes(role))],
        ["trash", "移入垃圾箱", roles.every((role) => ["inbox", "sent", "archive"].includes(role))],
        ["inbox", "移到收件箱", roles.every((role) => ["archive", "trash"].includes(role))],
      ].map(([action, label, allowed]) => allowed ? <button type="button" className="secondary-button" key={action}
        disabled={batch.busy || !batch.count} onClick={() => void batch.run(action)}>{label}</button> : null)}
      <button type="button" className="secondary-button" disabled={batch.busy} onClick={() => batch.setEnabled(false)}>结束选择</button>
    </> : <button type="button" className="secondary-button" disabled={batch.busy} onClick={() => batch.setEnabled(true)}>批量选择</button>}
    {batch.feedback ? <span role={batch.feedback.error ? "alert" : "status"}>{batch.feedback.text}</span> : null}
    {batch.canUndo ? <button type="button" className="secondary-button" disabled={batch.busy} onClick={() => void batch.undo()}>撤销未同步的移动</button> : null}
  </div>;
}
