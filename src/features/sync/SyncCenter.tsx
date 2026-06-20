import { useEffect, useState } from "react";
import { Link2, RefreshCw, Server, X } from "lucide-react";
import { backend, type HostStatus } from "../../lib/backend";
import { validatePairingCode } from "./sync-state";

export function SyncCenter({ onClose }: { onClose: () => void }) {
  const [platform, setPlatform] = useState<"android" | "windows" | "other">("other");
  const [host, setHost] = useState<HostStatus | null>(null);
  const [pairing, setPairing] = useState<{code:string;expiresAt:string} | null>(null);
  const [address, setAddress] = useState("");
  const [code, setCode] = useState("");
  const [message, setMessage] = useState("仅同步阅读位置，不传输书籍、音频或密钥。");
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    backend.platformName().then(async value => {
      setPlatform(value);
      if (value === "windows") setHost(await backend.syncHostStatus());
    }).catch(error => setMessage(String(error)));
  }, []);

  const toggleHost = async () => {
    setBusy(true);
    try {
      const next = host?.enabled ? await backend.stopSyncHost() : await backend.startSyncHost();
      setHost(next); setPairing(null);
      setMessage(next.enabled ? `主机已开启：${next.address || "本机 IP"}:${next.port}` : "同步主机已关闭");
    } catch (error) { setMessage(String(error)); } finally { setBusy(false); }
  };

  const createCode = async () => {
    try { setPairing(await backend.createSyncPairingCode()); }
    catch (error) { setMessage(String(error)); }
  };

  const pair = async () => {
    if (!validatePairingCode(code)) { setMessage("请输入 6 位数字配对码"); return; }
    setBusy(true);
    try { await backend.pairSyncHost(address, code); setMessage("配对成功，可以立即同步阅读进度"); }
    catch (error) { setMessage(String(error)); } finally { setBusy(false); }
  };

  const sync = async () => {
    setBusy(true);
    try {
      const result = await backend.syncProgressNow();
      setMessage(result.conflicts ? `已同步 ${result.applied} 本，${result.conflicts} 本需要处理冲突` : `同步完成：${result.applied} 本书已更新`);
    } catch (error) { setMessage(String(error)); } finally { setBusy(false); }
  };

  return <div className="modal-backdrop"><section className="sync-center" role="dialog" aria-modal="true" aria-labelledby="sync-title">
    <header><div><p className="eyebrow">LOCAL PROGRESS</p><h2 id="sync-title">局域网同步</h2></div><button className="icon-button" onClick={onClose} aria-label="关闭同步"><X/></button></header>
    <div className="sync-scroll">
      <div className="sync-privacy"><Link2/><span><strong>只交换阅读进度</strong><small>按书籍与章节 SHA-256 指纹匹配；正文、书签、音频、设置和 API Key 始终留在本机。</small></span></div>
      {platform === "windows" && <section className="sync-card">
        <div className="sync-card-title"><Server/><span><strong>Windows 同步主机</strong><small>{host?.enabled ? "同一 Wi-Fi 下可连接" : "默认关闭"}</small></span></div>
        {host?.enabled && <code>{host.address || "本机局域网 IP"}:{host.port}</code>}
        {pairing && <div className="pairing-code"><small>5 分钟内有效</small><strong>{pairing.code}</strong></div>}
        <div className="sync-actions"><button className="secondary-button" onClick={toggleHost} disabled={busy}>{host?.enabled ? "关闭主机" : "开启主机"}</button>{host?.enabled && <button className="primary-button" onClick={createCode}>生成配对码</button>}</div>
      </section>}
      {platform === "android" && <section className="sync-card">
        <div className="sync-card-title"><Server/><span><strong>连接 Windows</strong><small>在 Windows 同步页查看地址和配对码</small></span></div>
        <label>电脑地址<input value={address} onChange={event => setAddress(event.target.value)} placeholder="192.168.1.8:49152"/></label>
        <label>6 位配对码<input inputMode="numeric" maxLength={6} value={code} onChange={event => setCode(event.target.value.replace(/\D/g,""))} placeholder="000000"/></label>
        <div className="sync-actions"><button className="secondary-button" onClick={pair} disabled={busy}>配对电脑</button><button className="primary-button" onClick={sync} disabled={busy}><RefreshCw/>立即同步</button></div>
      </section>}
      <p className="sync-message" role="status">{message}</p>
    </div>
  </section></div>;
}
