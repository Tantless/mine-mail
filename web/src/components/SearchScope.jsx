import { useEffect, useRef, useState } from "react";
import { mailApi } from "../services/mailApi.js";
import { userFacingErrorMessage } from "../utils/userFacingError.js";

export function SearchScope({ accountId, accountLabel, folder, folderLabel, online, onIndexed, client = mailApi }) {
  const [batch, setBatch] = useState(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState(null);
  const active = useRef(true);
  const inFlight = useRef(false);
  const onIndexedRef = useRef(onIndexed);
  onIndexedRef.current = onIndexed;
  useEffect(() => { active.current = true; return () => { active.current = false; }; }, []);
  const supported = ["inbox", "sent", "archive", "trash"].includes(folder);
  const index = async () => {
    if (inFlight.current) return;
    inFlight.current = true;
    setBusy(true);
    setError(null);
    try {
      const result = await client.indexMailboxBodies(accountId, folder, batch?.nextCursor || null);
      if (!active.current) return;
      setBatch(result);
      if (result.failed) setError("部分正文获取失败，已获取内容已保留，请重试本批。");
    } catch (cause) {
      if (active.current) setError(userFacingErrorMessage(cause, "正文补充未完成，请联网后重试"));
    } finally {
      inFlight.current = false;
      if (active.current) {
        setBusy(false);
        void onIndexedRef.current?.();
      }
    }
  };
  return <div className="mail-search-scope">
    <p>搜索范围：{accountLabel || "当前账户"} · {folderLabel}。仅检索已同步的邮件信息和已缓存正文，缓存清理后正文命中可能减少。</p>
    {supported ? <>
      <button type="button" className="secondary-button" disabled={busy || !online || batch?.complete} onClick={() => void index()}>
        {busy ? "正在补充正文…" : batch?.complete ? "本轮补充完成" : error ? "重试补充正文" : batch ? "继续补充下一批" : "补充正文索引（每批 20 封）"}
      </button>
      {!online ? <span>联网后可补充正文。</span> : null}
      {batch ? <p role="status">本批新增 {batch.fetched} 封，已有缓存 {batch.alreadyCached} 封。{batch.complete ? "已检查当前已同步邮件；不代表远端全量邮件。" : "仅检查当前文件夹的已同步邮件。"}</p> : null}
    </> : <p>{folder === "starred" ? "需要补充正文时，请进入对应的收件箱、已发送或归档。" : "草稿和发件队列仅检索本地内容。"}</p>}
    {error ? <p role="alert">{error}</p> : null}
  </div>;
}
