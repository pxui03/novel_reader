import type { SyncConflict, SyncProgress } from "../../lib/backend";

function Position({ label, value }: { label: string; value: SyncProgress | null }) {
  return <div className="conflict-position"><strong>{label}</strong>{value ? <><span>第 {value.paragraphIndex + 1} 段 · {Math.round(value.chapterProgress * 100)}%</span><small>{new Date(value.updatedAt).toLocaleString()} · {value.readingMode === "page" ? "翻页" : "滚动"}</small></> : <span>没有可用位置</span>}</div>;
}

export function ConflictDialog({ conflict, busy, onChoose }: { conflict: SyncConflict; busy: boolean; onChoose: (choice:"host"|"client")=>void }) {
  return <article className="conflict-card">
    <header><strong>进度冲突</strong><small>书籍 {conflict.bookFingerprint.slice(0,8)}…</small></header>
    <div className="conflict-compare"><Position label="Windows" value={conflict.host}/><Position label="Android" value={conflict.client}/></div>
    <p>两端都从上次同步位置继续阅读，请明确保留一个位置。</p>
    <div className="sync-actions"><button className="secondary-button" disabled={busy || !conflict.host} onClick={()=>onChoose("host")}>保留 Windows</button><button className="primary-button" disabled={busy} onClick={()=>onChoose("client")}>保留 Android</button></div>
  </article>;
}
