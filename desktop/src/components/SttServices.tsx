import { notifySttServicesChanged, onSttServicesChanged } from "../sttServicesEvents";
import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { flushSync } from "react-dom";
import { invoke } from "@tauri-apps/api/core";
import { GripIcon, Row } from "../ui";
import { CLOUD_STT } from "./sttProviders";
import ProviderGuide, { type GuideEntry } from "./ProviderGuide";
import "../styles/onboarding.css";

/** 後端 `get_stt_services` 的資料形狀。 */
export interface SttService {
  id: string;
  name: string;
  model_label: string | null;
  host: string | null;
  enabled: boolean;
  has_key: boolean;
  consented: boolean;
  /** 這把金鑰也給 AI 整理用（Gemini、OpenAI）；由後端依同一份規則算出。 */
  shares_polish_key?: boolean;
  no_verbatim: boolean | null;
  use_keyterms: boolean | null;
  models: SttModel[];
  selected_model: string | null;
  /** 目前模型的暫停狀態（只在記憶體）；沒有暫停為 null。 */
  health: "quota_exhausted" | "busy" | "needs_attention" | null;
  /** 額度預計恢復時間（ISO-8601 UTC）；不知道為 null。 */
  health_until: string | null;
  /** true＝health_until 只是下次試探時間，不是服務的額度重置時間。 */
  health_retry: boolean;
  /** 需要處理的原因：金鑰無效或權限不足。 */
  health_reason: "auth" | "permission" | null;
  /** 最近查到的剩餘額度（只有 ElevenLabs、Deepgram 能查）；這次執行還沒查到為 null。 */
  quota?: { remaining: number; limit: number | null; unit: "credits" | "usd"; resets_at: string | null } | null;
  /** 最近一次查不到額度的原因；"no_permission"＝金鑰沒開查詢權限。 */
  quota_error?: "unsupported" | "no_permission" | "auth" | "unavailable" | "unreadable" | null;
}
export interface SttModel {
  id: string;
  label: string;
  description: string;
  recommended: boolean;
  free_quota: { level: string; source: string; warn: boolean } | null;
  /** 這台 Mac 最近成功聽寫的辨識耗時中位數（毫秒）；沒用過為 null。 */
  median_ms: number | null;
  samples: number;
}
export interface SttServicesView {
  services: SttService[];
  /** 「加入雲端服務」面板的資料（後端 stt/guide.rs）。 */
  guide?: GuideEntry[];
  guide_verified_on?: string;
  active: string;
  last_error: string | null;
  /** 使用者是否已確認「失敗時自動換下一個」。 */
  failover_ack: boolean;
}

type Tone = "muted" | "warn";
interface Meta {
  keySite: string;
  keyNote?: string;
  /** 金鑰已存好時，金鑰列的一句說明（計費方式）。 */
  billing: string;
  /** 允許傳送音訊的第一句；第二句是需要留意的提醒（可省略）。 */
  consentText: string;
  consentWarn?: string;
  source: string;
  disclose: [label: string, value: ReactNode, tone?: Tone][];
  /** 能查剩餘額度的服務：查不到時提示要開的金鑰權限。 */
  quotaPermission?: string;
}
/** 揭露內容依 2026 年 12 月官方文件，說法要跟「加入雲端服務」面板（stt/guide.rs）一致；官方沒寫的寫「官方文件未說明」。 */
const META: Record<string, Meta> = {
  elevenlabs: {
    keySite: "ElevenLabs",
    keyNote: "建立金鑰時需開啟 Speech to Text 權限",
    billing: "免費方案每月 4.5 小時（非商業用途）；超過依你的 ElevenLabs 方案計費",
    consentText: "音訊將傳送至 ElevenLabs 辨識。",
    source: "ElevenLabs API 文件",
    quotaPermission: "到 ElevenLabs 編輯金鑰，開啟 User 的 Read 權限",
    disclose: [
      ["資料保留", "預設保留記錄；零保留僅限企業方案"],
      ["模型訓練", "可在 ElevenLabs 帳號設定關閉「資料用於訓練」"],
    ],
  },
  gemini: {
    keySite: "Google AI Studio",
    billing: "免費方案 · 未在 Google 綁定付款就不會收費",
    consentText: "音訊將傳送至 Google 辨識。",
    consentWarn: "免費方案的內容可能用於改進 Google 產品。",
    source: "Gemini API 附加服務條款",
    disclose: [
      ["資料保留", "限期保留，用於偵測濫用"],
      ["模型訓練", <>免費方案：可能用於改進 Google 產品，並可能經人工審閱<br />付費方案：不使用</>, "warn"],
    ],
  },
  groq: {
    keySite: "Groq Console",
    billing: "免費方案 · 每天最多 8 小時音訊、2,000 次；升級 Developer 方案才要綁付款方式",
    consentText: "音訊將傳送至 Groq 辨識。",
    source: "Groq 官方文件",
    disclose: [
      ["資料保留", "預設不保留；除錯或濫用調查最多 30 天，可在 Groq 後台開啟零保留"],
      ["模型訓練", "官方文件未說明", "muted"],
    ],
  },
  deepgram: {
    keySite: "Deepgram Console",
    billing: "註冊贈送 US$200 · 用完才需付費",
    consentText: "音訊將傳送至 Deepgram 辨識。",
    source: "Deepgram 官方文件",
    quotaPermission: "需要有 billing:read 權限的金鑰（Deepgram 管理員金鑰）",
    disclose: [
      ["資料保留", "ShuoType 已選擇不參加模型改進計畫：只保留到處理完成"],
      ["使用紀錄", "字典詞彙在 Deepgram 的使用紀錄中會被遮蔽，不以原文保存"],
      ["模型訓練", "不使用（ShuoType 每次請求都退出模型改進計畫）"],
    ],
  },
  openai: {
    keySite: "OpenAI Platform",
    billing: "依用量計費 · GPT Transcribe 約每分鐘 US$0.0045",
    consentText: "音訊將傳送至 OpenAI 辨識。",
    source: "OpenAI API 文件",
    disclose: [
      ["資料保留", "不保留"],
      ["模型訓練", "不使用，除非你主動同意"],
    ],
  },
  mistral: {
    keySite: "Mistral Console",
    billing: "依用量計費 · 每分鐘 US$0.0035；需先在 Mistral 儲值",
    consentText: "音訊將傳送至 Mistral 辨識。",
    consentWarn: "預設可能用於改進 Mistral 模型，可在 Mistral 後台的 Privacy 關閉。",
    source: "Mistral 官方文件",
    disclose: [
      ["資料保留", "官方文件未說明", "muted"],
      ["模型訓練", "免費模式可能拿來訓練，付費方案官方文件未說明是否預設使用；都可在 Mistral 後台關閉", "warn"],
    ],
  },
};
/** 字典詞彙開關的說明（含各家的額外費用）。 */
const KEYTERMS_NOTE: Record<string, string> = {
  elevenlabs: "傳送最多 100 個字典詞彙以提高專有名詞辨識率；ElevenLabs 加收 20%。",
  groq: "傳送字典詞彙以提高專有名詞辨識率。",
  openai: "傳送最多 100 個字典詞彙以提高專有名詞辨識率。",
  mistral: "傳送最多 100 個字典詞彙以提高專有名詞辨識率。",
  deepgram: "傳送最多 50 個字典詞彙以提高專有名詞辨識率；Deepgram 每分鐘加收約 US$0.0013。",
};

/** 停用的服務不看暫停狀態（後端可能還留著舊的暫停）。 */
const healthOf = (s: SttService) => (s.enabled ? s.health : null);
const hhmm = (d: Date) => `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
/** 今天只寫時間；明天寫「明天 HH:MM」；更晚寫日期（`withTime` 為 false 時只寫日期）。 */
function when(iso: string, now = new Date(), withTime = true) {
  const d = new Date(iso);
  const day = (x: Date) => new Date(x.getFullYear(), x.getMonth(), x.getDate()).getTime();
  const days = Math.round((day(d) - day(now)) / 86_400_000);
  if (days <= 0) return withTime ? hhmm(d) : "今天";
  if (days === 1) return withTime ? `明天 ${hhmm(d)}` : "明天";
  const date = `${d.getMonth() + 1}月${d.getDate()}日`;
  return withTime ? `${date} ${hhmm(d)}` : date;
}
/** 列表副標上的剩餘額度；額度用完時由狀態標籤說明，這裡不重複。 */
function quotaText(s: SttService, now = new Date()) {
  const q = s.quota;
  if (!s.enabled || !q) return null;
  // 重置時間已過：這份數字已過時，不顯示。
  if (q.resets_at && Date.parse(q.resets_at) <= now.getTime()) return null;
  // 用完又暫停時由狀態標籤說明；還剩一點卻被拒（點數不夠長錄音）則照樣顯示餘額。
  if (q.remaining <= 0 && healthOf(s) === "quota_exhausted") return null;
  const left = q.unit === "usd"
    ? `剩餘 US$${q.remaining.toFixed(2)}`
    : `剩餘 ${Math.floor(q.remaining).toLocaleString("en-US")} 點`;
  const reset = q.resets_at && !Number.isNaN(Date.parse(q.resets_at)) ? ` · ${when(q.resets_at, now, false)}重置` : "";
  return left + reset;
}

/** 列副標上的狀態：同一件事只講一次；只有要使用者處理的（缺金鑰、缺同意、金鑰或權限有問題）才用警示色。 */
function statusOf(s: SttService): [warn: boolean, text: string] {
  const health = healthOf(s);
  if (health === "needs_attention") return [true, "需要處理"];
  if (!s.has_key) return [true, "需要金鑰"];
  if (!s.consented) return [true, "需要同意"];
  if (health === "quota_exhausted") return [false, s.health_until && !Number.isNaN(Date.parse(s.health_until)) ? s.health_retry ? `額度用完 · ${when(s.health_until)} 再試` : `額度用完 · 約 ${when(s.health_until)} 恢復` : "額度用完 · 稍後再試"];
  if (health === "busy") return [false, "暫時忙碌"];
  return [false, ""];
}

const LOCK = <svg width="14" height="16" viewBox="0 0 14 16" aria-hidden="true"><rect x="1.75" y="7" width="10.5" height="7.5" rx="2" fill="none" stroke="currentColor" strokeWidth="1.4" /><path d="M4.25 7V5a2.75 2.75 0 0 1 5.5 0v2" fill="none" stroke="currentColor" strokeWidth="1.4" /></svg>;

interface Props {
  /** 本機那一列的副標，例如「Large v3 · 在這台 Mac 上處理」。 */
  localSub: string;
  localReady: boolean;
  /** 本機展開後顯示的內容（模型選擇）。 */
  localDetail?: ReactNode;
  locked?: boolean;
  onChanged?: () => void;
}

export default function SttServices({ localSub, localReady, localDetail, locked = false, onChanged }: Props) {
  const [view, setView] = useState<SttServicesView | null>(null);
  const [order, setOrder] = useState<string[]>([]);
  const [openId, setOpenId] = useState<string | null>(null);
  const [menuOpen, setMenuOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  /** 連線測試：進行中的服務與最近一次結果（展開區收合或金鑰變更時清掉）。 */
  const [checking, setChecking] = useState<string | null>(null);
  const [checkMsg, setCheckMsg] = useState<{ id: string; ok: boolean; text: string } | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [keyDraft, setKeyDraft] = useState<Record<string, string>>({});
  const [changingKey, setChangingKey] = useState<Record<string, boolean>>({});
  const [confirmRemoveKey, setConfirmRemoveKey] = useState<string | null>(null);
  /** 第 3 層（模型比較、資料如何處理、進階選項）：依「服務:區塊」記錄是否展開。 */
  const [l3, setL3] = useState<Record<string, boolean>>({});
  const listRef = useRef<HTMLDivElement>(null);
  const cardRefs = useRef(new Map<string, HTMLDivElement>());
  const addRef = useRef<HTMLButtonElement>(null);
  const clearAfterRender = useRef(false);
  const requestVersion = useRef(0);
  const mutation = useRef(false);
  /** 拖曳中的狀態（見下方拖曳區）；輪詢也要看它，所以宣告在這裡。 */
  const drag = useRef<null | { id: string; from: number; to: number; startY: number; base: number; tops: number[]; step: number; ids: string[] }>(null);
  /** 從放開拖曳到新順序存好之間為 true：這段時間的輪詢結果是舊順序，不能套用。 */
  const dropPending = useRef(false);
  const interactionVersion = useRef(0);
  const currentLock = useRef(locked);
  const openLocalByDefault = useRef(false);
  useLayoutEffect(() => { openLocalByDefault.current = !localReady && Boolean(localDetail); }, [localReady, localDetail]);
  useLayoutEffect(() => {
    currentLock.current = locked;
    ++interactionVersion.current;
    return () => { currentLock.current = true; };
  }, [locked]);

  // 收合前歸還焦點，避免焦點留在即將 inert 的內容中。
  const changeOpen = (next: string | null) => {
    setCheckMsg(null);
    if (openId && openId !== next) {
      const card = cardRefs.current.get(openId);
      if (card?.querySelector(".svc-detail-clip")?.contains(document.activeElement)) {
        card.querySelector<HTMLButtonElement>(".svc-chev")?.focus();
      }
    }
    setOpenId(next);
  };
  const toggleL3 = (key: string, trigger: HTMLButtonElement) => {
    const panel = listRef.current?.querySelector(`[data-l3="${key}"]`);
    if (l3[key] && panel?.contains(document.activeElement)) trigger.focus();
    setL3((cur) => ({ ...cur, [key]: !cur[key] }));
  };

  const apply = (next: SttServicesView) => {
    if (!next || !Array.isArray(next.services)) return;
    setView(next);
    setOrder(next.services.map((s) => s.id));
    notifySttServicesChanged();
    onChanged?.();
  };
  useEffect(() => {
    let alive = true;
    const reload = async () => {
      if (mutation.current || dropPending.current || drag.current) return;
      const version = ++requestVersion.current;
      try {
        const v = await invoke<SttServicesView>("get_stt_services");
        if (!alive || version !== requestVersion.current || mutation.current || dropPending.current || drag.current) return;
        const safe = v && Array.isArray(v.services) ? v : { services: [], active: "local", last_error: null, failover_ack: true };
        setView(safe);
        setOrder(safe.services.map((s) => s.id));
        ++interactionVersion.current;
        // 首次設定第 1 步：沒有雲端服務、本機模型又還沒下載時，直接把本機列展開，
        // 新手才看得到「下載並使用」，不必先猜要點哪一列。
        if (openLocalByDefault.current && safe.services.length === 0) setOpenId((current) => current ?? "local");
      } catch (reason) { if (alive && version === requestVersion.current) setError(String(reason)); }
    };
    void reload();
    const visible = () => { if (document.visibilityState === "visible") void reload(); };
    const timer = window.setInterval(visible, 5000);
    document.addEventListener("visibilitychange", visible);
    const unsubscribe = onSttServicesChanged(visible);
    return () => {
      alive = false;
      window.clearInterval(timer);
      document.removeEventListener("visibilitychange", visible);
      unsubscribe();
    };
  }, [locked]);
  // 打開設定頁時查一次剩餘額度（後端只用已讀過的金鑰、10 分鐘內不重查）；不隨聽寫狀態重跑。
  useEffect(() => {
    let alive = true;
    Promise.resolve(invoke("refresh_stt_quota"))
      .then(() => { if (alive) notifySttServicesChanged(); })
      .catch(() => { /* 額度只是附加資訊 */ });
    return () => { alive = false; };
  }, []);

  const run = async (cmd: string, args: Record<string, unknown>) => {
    if (currentLock.current || mutation.current) return false;
    mutation.current = true;
    ++requestVersion.current;
    ++interactionVersion.current;
    setBusy(true);
    setError(null);
    try {
      const result = await invoke<SttServicesView>(cmd, args);
      if (cmd === "set_stt_service_key") setCheckMsg(null);
      apply(result);
      return true;
    } catch (reason) {
      setOrder(view?.services.map((s) => s.id) ?? []);
      setError(String(reason));
      return false;
    } finally {
      ++requestVersion.current;
      mutation.current = false;
      setBusy(false);
    }
  };
  const byId = (id: string) => view?.services.find((s) => s.id === id);
  const saveList = (ids: string[], enabled: (s: SttService) => boolean = (s) => s.enabled) =>
    run("update_stt_services", { services: ids.map((id) => byId(id)).filter((s): s is SttService => !!s).map((s) => ({ id: s.id, enabled: enabled(s) })) });

  /** 連線測試：不傳音訊；成功會解除「需要處理」暫停，所以成功後重抓清單。 */
  const checkConnection = async (id: string) => {
    if (currentLock.current || mutation.current) return;
    mutation.current = true;
    // 測試連線之前送出的輪詢結果比較舊，回來時不能蓋掉測試後的狀態。
    ++requestVersion.current;
    setBusy(true);
    setChecking(id);
    setCheckMsg(null);
    setError(null);
    try {
      const text = await invoke<string>("check_stt_service", { id });
      setCheckMsg({ id, ok: true, text: String(text) });
      apply(await invoke<SttServicesView>("get_stt_services"));
    } catch (reason) { setCheckMsg({ id, ok: false, text: String(reason) }); }
    finally { ++requestVersion.current; mutation.current = false; setBusy(false); setChecking(null); }
  };
  /** 新增服務＝逐家明確同意：加入清單後立刻記錄這一家的傳送同意（後端在金鑰與同意齊全時自動啟用）。 */
  const add = async (id: string) => {
    setMenuOpen(false);
    const ok = await run("update_stt_services", {
      services: [...(view?.services ?? []).map((s) => ({ id: s.id, enabled: s.enabled })), { id, enabled: false }],
    });
    if (!ok) return;
    const consented = await run("set_stt_service_consent", { id, consented: true });
    if (!consented) {
      // 後端已加入該服務：用最新狀態取代 run 失敗時還原的舊清單，列才不會消失（錯誤訊息保留）。
      try { apply(await invoke<SttServicesView>("get_stt_services")); } catch { /* 錯誤訊息已顯示 */ }
    }
    changeOpen(id);
  };

  // ── 拖曳：被拖的列跟手；經過的列即時滑開讓位；放開後平順落位才真正換順序 ──
  const pending = useRef<null | { id: string; startY: number; top0: number; pointer: number; head: HTMLElement }>(null);
  const suppressClick = useRef(false);

  const beginDrag = () => {
    const p = pending.current!;
    pending.current = null;
    // 先「同步且無動畫」收起展開中的列，再量位置；否則展開區高度會讓位置算錯。
    if (openId) {
      listRef.current?.classList.add("svc-no-anim");
      flushSync(() => changeOpen(null));
      void listRef.current?.offsetHeight;
      listRef.current?.classList.remove("svc-no-anim");
    }
    const ids = order;
    const els = ids.map((id) => cardRefs.current.get(id)!);
    const from = ids.indexOf(p.id);
    const tops = els.map((el) => el.offsetTop);
    const step = ids.length < 2 ? els[from].offsetHeight : from < ids.length - 1 ? tops[from + 1] - tops[from] : tops[from] - tops[from - 1];
    drag.current = { id: p.id, from, to: from, startY: p.startY, base: p.top0 - tops[from], tops, step, ids };
    const card = els[from];
    card.classList.add("dragging");
    card.style.transition = "box-shadow .2s, background .15s";
    try { p.head.setPointerCapture(p.pointer); } catch { /* 合成事件沒有 pointer id */ }
    listRef.current?.classList.add("grabbing");
  };
  const onPointerDown = (e: React.PointerEvent, id: string) => {
    if (e.button !== 0 || locked || mutation.current) return;
    if ((e.target as HTMLElement).closest(".local-only-control, .svc-chev")) return;
    const card = cardRefs.current.get(id)!;
    pending.current = { id, startY: e.clientY, top0: card.offsetTop, pointer: e.pointerId, head: e.currentTarget as HTMLElement };
  };
  const onPointerMove = (e: React.PointerEvent) => {
    if (pending.current && !drag.current) {
      if (Math.abs(e.clientY - pending.current.startY) < 4) return;
      beginDrag();
    }
    const d = drag.current;
    if (!d) return;
    e.preventDefault();
    let t = d.base + (e.clientY - d.startY);
    t = Math.max(d.tops[0] - d.tops[d.from], Math.min(d.tops[d.ids.length - 1] - d.tops[d.from], t));
    cardRefs.current.get(d.id)!.style.transform = `translateY(${t}px) scale(1.015)`;
    const vis = d.tops[d.from] + t;
    let to = d.from, best = Infinity;
    d.tops.forEach((tp, k) => { const dist = Math.abs(vis - tp); if (dist < best) { best = dist; to = k; } });
    d.ids.forEach((id, j) => {
      if (id === d.id) return;
      const shift = d.from < j && j <= to ? -d.step : to <= j && j < d.from ? d.step : 0;
      cardRefs.current.get(id)!.style.transform = shift ? `translateY(${shift}px)` : "";
    });
    d.to = to;
  };
  const endDrag = () => {
    if (pending.current) { pending.current = null; return; }
    const d = drag.current;
    if (!d) return;
    drag.current = null;
    // 落位動畫到存檔完成前，進行中或新開始的輪詢都不能把順序改回去。
    dropPending.current = true;
    ++requestVersion.current;
    listRef.current?.classList.remove("grabbing");
    suppressClick.current = true;
    setTimeout(() => { suppressClick.current = false; }, 0);
    const card = cardRefs.current.get(d.id)!;
    card.classList.add("dropping");
    card.classList.remove("dragging");
    card.style.transition = "transform .22s var(--svc-ease), box-shadow .22s";
    card.style.transform = `translateY(${d.tops[d.to] - d.tops[d.from]}px)`;
    const version = interactionVersion.current;
    window.setTimeout(() => {
      if (currentLock.current || mutation.current || version !== interactionVersion.current) {
        dropPending.current = false;
        cardRefs.current.forEach((el) => { el.style.transform = ""; el.style.transition = ""; el.classList.remove("dropping"); });
        return;
      }
      const next = [...d.ids];
      next.splice(d.from, 1);
      next.splice(d.to, 0, d.id);
      clearAfterRender.current = true;
      setOrder(next);
      if (d.to === d.from) { dropPending.current = false; return; }
      void saveList(next).finally(() => { dropPending.current = false; });
    }, 230);
  };
  // 新順序渲染完成後，瞬間清掉所有拖曳位移（不播放動畫），畫面就停在新位置。
  useLayoutEffect(() => {
    if (!clearAfterRender.current) return;
    clearAfterRender.current = false;
    const list = listRef.current;
    list?.classList.add("svc-no-anim");
    cardRefs.current.forEach((el) => { el.style.transform = ""; el.style.transition = ""; el.classList.remove("dropping"); });
    void list?.offsetHeight;
    list?.classList.remove("svc-no-anim");
  }, [order]);
  const onKeyReorder = (e: React.KeyboardEvent, id: string) => {
    if (e.key !== "ArrowUp" && e.key !== "ArrowDown") return;
    e.preventDefault();
    if (locked || mutation.current) return;
    const i = order.indexOf(id), j = e.key === "ArrowUp" ? i - 1 : i + 1;
    if (j < 0 || j >= order.length) return;
    const next = [...order];
    [next[i], next[j]] = [next[j], next[i]];
    setOrder(next);
    void saveList(next);
  };

  const toggleOpen = (id: string) => changeOpen(openId === id ? null : id);
  const onHeadClick = (e: React.MouseEvent, id: string) => {
    if (suppressClick.current) return;
    if ((e.target as HTMLElement).closest(".local-only-control, .svc-grip")) return;
    toggleOpen(id);
  };
  const onEnable = (s: SttService, checked: boolean) => {
    // 沒有金鑰或同意時開關是停用的；保險起見仍改成展開設定，不送出開啟。
    if (checked && !(s.has_key && s.consented)) { changeOpen(s.id); return; }
    void saveList(order, (x) => (x.id === s.id ? checked : x.enabled));
  };

  const dataToggle = (id: string) => (
    <button className="svc-subtoggle" aria-expanded={!!l3[`${id}:data`]} onClick={(e) => toggleL3(`${id}:data`, e.currentTarget)}>資料如何處理 <span className="c" aria-hidden>›</span></button>
  );

  if (!view) return <>{error && <div className="config-error" role="alert">{error}</div>}</>;
  const none = view.services.length === 0;
  const disabled = locked || busy;
  const cloudReady = view.services.some((s) => s.enabled && s.has_key && s.consented);
  const confirmFor = (id: string) => {
    const meta = META[id];
    return meta && CLOUD_STT[id] ? { consentText: meta.consentText, consentWarn: meta.consentWarn } : undefined;
  };

  return (
    <div className="svc">
      <div className="svc-lead">
        {/* 只放一句靜態說明；尚未確認換手時，「知道了」只在首頁橫幅出現一次。 */}
        <p className="helper-text">{none ? "目前只用本機，音訊不會離開這台 Mac。" : "由上往下依序使用，失敗時改用下一個。"}</p>
        <div className="svc-add-wrap">
          <button ref={addRef} className="svc-add" aria-haspopup="dialog" aria-expanded={menuOpen} disabled={disabled} onClick={() => setMenuOpen(true)}>
            <span className="svc-plus" aria-hidden>＋</span>加入雲端服務
          </button>
          {menuOpen && <ProviderGuide
            entries={view.guide ?? []}
            verifiedOn={view.guide_verified_on ?? ""}
            added={order}
            confirmFor={confirmFor}
            onAdd={(id) => void add(id)}
            onClose={() => { setMenuOpen(false); window.setTimeout(() => addRef.current?.focus(), 0); }}
            onError={setError}
          />}
        </div>
      </div>

      <div className="svc-list" ref={listRef} onPointerMove={onPointerMove} onPointerUp={endDrag} onPointerCancel={endDrag}>
        {order.map((id) => {
          const s = byId(id);
          const meta = META[id];
          if (!s || !meta) return null;
          const [warn, text] = statusOf(s);
          const ready = s.has_key && s.consented;
          const quota = quotaText(s);
          const selectedModel = s.models.find((m) => m.id === s.selected_model);
          // 模型改成下拉：選項只寫名稱，選中那個的說明（與免費額度很少的提醒）放在列說明。
          const modelSub = [selectedModel?.description, selectedModel?.free_quota?.warn ? `免費額度${selectedModel.free_quota.level}` : null].filter(Boolean).join("；");
          const open = openId === id;
          const editingKey = !s.has_key || changingKey[id];
          const reason = healthOf(s) === "needs_attention" ? s.health_reason : null;
          const keyHint = reason === "auth" ? "金鑰無效，更換後按測試連線" : reason === "permission" ? "權限不足，調整後按測試連線重新開啟" : null;
          return (
            <div key={id} className={`svc-card ${open ? "open" : ""}`} ref={(el) => { if (el) cardRefs.current.set(id, el); else cardRefs.current.delete(id); }}>
              <div className="svc-item" onPointerDown={(e) => onPointerDown(e, id)} onClick={(e) => onHeadClick(e, id)}>
                <span className="svc-grip" tabIndex={disabled ? -1 : 0} role="button" aria-disabled={disabled} aria-label={`${s.name}：拖曳或按上下鍵調整順序`} onKeyDown={(e) => onKeyReorder(e, id)}><GripIcon /></span>
                <div className="svc-main"><div className="svc-name">{s.name}</div><div className="svc-sub">{s.model_label}{quota && <> · {quota}</>}{text && <> · <span className={warn ? "svc-state warn" : "svc-state"}>{text}</span></>}</div></div>
                <button className="svc-chev" aria-expanded={open} aria-label={`${open ? "收合" : "展開"} ${s.name} 設定`} title={open ? "收合" : "展開"} onClick={(e) => { e.stopPropagation(); toggleOpen(id); }}>›</button>
                <label className="local-only-control svc-switch"><input type="checkbox" role="switch" aria-label={`開啟 ${s.name}`} checked={s.enabled} disabled={disabled || (!ready && !s.enabled)} onChange={(e) => onEnable(s, e.target.checked)} /></label>
              </div>
              <div className="svc-detail-wrap"><div className="svc-detail-clip" inert={!open}><div className="svc-detail">
                <Row label="金鑰" sub={<>
                  {!s.has_key || changingKey[id] ? <span className="svc-key-sub">
                    <button className="svc-link" onClick={() => void invoke("open_stt_key_page", { id }).catch((r) => setError(String(r)))}>到 {meta.keySite} 取得 ↗</button>
                    {meta.keyNote && <span>{meta.keyNote}</span>}
                    {s.has_key && s.shares_polish_key && <span>AI 整理也會改用新金鑰。</span>}
                  </span> : keyHint ? <span className="warn">{keyHint}</span> : meta.billing}
                  {checkMsg?.id === id && <><br /><span className={checkMsg.ok ? "svc-check-ok" : "warn"} role="status">{checkMsg.text}</span></>}
                  {/* 已同意：不再有獨立開關，「資料如何處理」改放在金鑰說明下方 */}
                  {s.consented && <><br />{dataToggle(id)}</>}
                </>}>
                  <div className="svc-keyctl">
                    {editingKey ? <>
                      <input className="select" type="password" aria-label={`${s.name} 金鑰`} autoComplete="off" spellCheck={false} placeholder="貼上金鑰" disabled={disabled}
                        value={keyDraft[id] ?? ""} onChange={(e) => setKeyDraft((d) => ({ ...d, [id]: e.target.value }))} />
                      <button className="btn" disabled={disabled || !(keyDraft[id] ?? "").trim()} onClick={async () => {
                        if (await run("set_stt_service_key", { id, key: keyDraft[id] ?? "" })) {
                          setKeyDraft((d) => ({ ...d, [id]: "" }));
                          setChangingKey((c) => ({ ...c, [id]: false }));
                        }
                      }}>儲存</button>
                      {s.has_key && <button className="btn" disabled={disabled} onClick={() => setChangingKey((c) => ({ ...c, [id]: false }))}>取消</button>}
                    </> : <>
                      <span className="helper-text">已儲存於鑰匙圈</span>
                      <button className="btn" disabled={disabled} onClick={() => setChangingKey((c) => ({ ...c, [id]: true }))}>更換</button>
                      <button className="btn" disabled={disabled} onClick={() => void checkConnection(id)}>{checking === id ? "測試中…" : "測試連線"}</button>
                      <button className="btn danger-quiet" disabled={disabled} onClick={() => setConfirmRemoveKey(id)}>移除金鑰</button>
                    </>}
                  </div>
                </Row>
                {confirmRemoveKey === id && s.has_key && <div className="config-warning" role="alertdialog" aria-label={`確認移除 ${s.name} 金鑰`}>
                  <p>從鑰匙圈移除 {s.name} 的金鑰，並關閉這個服務；之後要重新貼上金鑰才能使用。{s.shares_polish_key && `AI 整理若使用 ${s.name}，也是用這把金鑰，會一起無法使用。`}</p>
                  <div className="service-actions">
                    <button className="btn" onClick={() => setConfirmRemoveKey(null)}>取消</button>
                    <button className="btn danger-quiet" disabled={disabled} onClick={async () => { if (await run("set_stt_service_key", { id, key: "" })) setConfirmRemoveKey(null); }}>移除</button>
                  </div>
                </div>}

                {/* 只有一個模型就不顯示模型列（沒有選擇就不顯示） */}
                {s.models.length > 1 && <Row label="模型" sub={modelSub}>
                    <select className="select svc-model-select" aria-label={`${s.name} 模型`} value={s.selected_model ?? ""} disabled={disabled}
                      onChange={(e) => { if (e.target.value !== s.selected_model) void run("set_stt_service_model", { id, model: e.target.value }); }}>
                      {s.models.map((m) => <option key={m.id} value={m.id}>{m.label}{m.recommended ? "（推薦）" : ""}</option>)}
                    </select>
                  </Row>}

                {/* 舊資料相容：尚未同意（舊版加入或同意被撤回）的服務仍顯示原本的開關 */}
                {!s.consented && <Row label="允許傳送音訊" sub={<>
                    {meta.consentText}{meta.consentWarn && <><br /><span className="warn">{meta.consentWarn}</span></>}
                    <br />{dataToggle(id)}
                  </>}>
                  <label className="local-only-control"><input type="checkbox" role="switch" aria-label={`允許傳送音訊至 ${s.name}`} checked={s.consented} disabled={disabled}
                    onChange={(e) => void run("set_stt_service_consent", { id, consented: e.target.checked })} /></label>
                </Row>}
                <div className={`svc-l3 ${l3[`${id}:data`] ? "open" : ""}`} data-l3={`${id}:data`} inert={!l3[`${id}:data`]}><div>
                  <div className="svc-disclose">
                    <div className="svc-disclose-row"><b>傳送至</b><span className="mono">{s.host}</span></div>
                    {meta.disclose.map(([label, value, tone]) => <div key={label} className="svc-disclose-row"><b>{label}</b><span className={tone ?? ""}>{value}</span></div>)}
                    {meta.quotaPermission && <div className="svc-disclose-row"><b>查詢額度</b><span>打開設定頁或額度用完時，用金鑰查剩餘額度；不送音訊、不扣額度{s.quota_error === "no_permission" && <><br /><span className="muted">目前查不到：{meta.quotaPermission}</span></>}</span></div>}
                    <div className="svc-disclose-foot">資料來源：{meta.source}（2026 年 12 月）</div>
                  </div>
                </div></div>

                {/* 服務專屬開關收在「進階選項」；沒有就不顯示 */}
                {(s.no_verbatim !== null || s.use_keyterms !== null) && <>
                  <div className="svc-adv"><button className="svc-adv-head" aria-expanded={!!l3[`${id}:adv`]} onClick={(e) => toggleL3(`${id}:adv`, e.currentTarget)}><span className="c" aria-hidden>›</span>進階選項</button></div>
                  <div className={`svc-l3 ${l3[`${id}:adv`] ? "open" : ""}`} data-l3={`${id}:adv`} inert={!l3[`${id}:adv`]}><div>
                    {s.no_verbatim !== null && <Row label="去除口語贅詞" sub="移除「嗯」「呃」等填充詞與中途重說的片段。">
                      <label className="local-only-control"><input type="checkbox" role="switch" aria-label="去除口語贅詞" checked={s.no_verbatim} disabled={disabled}
                        onChange={(e) => void run("set_stt_service_option", { id, option: "no_verbatim", value: e.target.checked })} /></label>
                    </Row>}
                    {s.use_keyterms !== null && <Row label="使用字典詞彙" sub={KEYTERMS_NOTE[id] ?? KEYTERMS_NOTE.groq}>
                      <label className="local-only-control"><input type="checkbox" role="switch" aria-label="使用字典詞彙" checked={s.use_keyterms} disabled={disabled}
                        onChange={(e) => void run("set_stt_service_option", { id, option: "use_keyterms", value: e.target.checked })} /></label>
                    </Row>}
                  </div></div>
                </>}
                {/* 收合靠點標題列或箭頭，不另放「完成」；狀態已寫在副標，這裡不重複。 */}
                <div className="svc-foot">
                  <button className="svc-link muted" disabled={disabled} onClick={() => { changeOpen(null); void saveList(order.filter((x) => x !== id)); }}>移除服務</button>
                </div>
              </div></div></div>
            </div>
          );
        })}
        <div className={`svc-card is-local ${openId === "local" ? "open" : ""}`} ref={(el) => { if (el) cardRefs.current.set("local", el); else cardRefs.current.delete("local"); }}>
          <div className="svc-item" onClick={() => localDetail && toggleOpen("local")}>
            <span className="svc-grip locked" title="本機固定在最後，作為備用">{LOCK}</span>
            {/* 沒有雲端可用時本機是唯一路線，未下載才算要處理；只是備用時照實寫「未下載」。 */}
            <div className="svc-main"><div className="svc-name">本機 Whisper</div><div className="svc-sub">{localSub}{!localReady && <> · <span className={cloudReady ? "svc-state" : "svc-state warn"}>{cloudReady ? "未下載" : "需要下載"}</span></>}</div></div>
            {localDetail ? <button className="svc-chev" aria-expanded={openId === "local"} aria-label={`${openId === "local" ? "收合" : "展開"} 本機模型設定`} title={openId === "local" ? "收合" : "展開"} onClick={(e) => { e.stopPropagation(); toggleOpen("local"); }}>›</button> : <span />}
            <span />
          </div>
          {localDetail && <div className="svc-detail-wrap"><div className="svc-detail-clip" inert={openId !== "local"}><div className="svc-detail">{localDetail}</div></div></div>}
        </div>
      </div>
      {!none && <p className="helper-text">關閉的服務不會收到你的音訊。</p>}
      {(error || view.last_error) && <div className={error ? "config-error" : "config-warning"} role={error ? "alert" : "status"}>{error ?? `上次辨識未完成：${view.last_error}`}</div>}
    </div>
  );
}
