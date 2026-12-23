import { clickedOutside, useModalFromFocus } from "../dialogs";
import { useEffect, useId, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { microphoneBlocked, type MicLevel, type Status } from "../types";
import { GripIcon, LevelBar } from "../ui";
import { AUTO, isOtherDevice, itemName, sortByRanking } from "../microphones";
import "../styles/dialogs.css";


function move<T>(list: T[], from: number, to: number): T[] {
  const next = [...list];
  const [item] = next.splice(from, 1);
  next.splice(to, 0, item);
  return next;
}

/**
 * 「選擇麥克風」對話框。選擇模式點一支就立刻排到第一（同選單列）；
 * 「編輯順序」在同一個視窗切換，可拖曳或 Option＋上下鍵調整整份排名；選過兩支以上裝置才有東西可排，才顯示入口。
 * 選擇模式開著時收音條一直跑（同 macOS「聲音→輸入」的輸入音量），聽到聲音也不停；
 * 後端測試只用開始當下的設定，所以換裝置後要重新開始（在這裡選、選單列換、插拔讓「自動」改選別支都算）；
 * 視窗失焦時後端會先放掉麥克風，失焦期間不重開，回到視窗再接著量。
 * 「自動」寫出目前選到哪一支；排第一的裝置沒接上時，灰字列在清單裡，看得出設定列為什麼警示。
 */
export default function MicrophonePicker({ status, mic, onChanged, onClose }: {
  status: Status;
  mic: MicLevel;
  onChanged: () => void;
  onClose: () => void;
}) {
  const dialog = useModalFromFocus();
  const headingRef = useRef<HTMLHeadingElement>(null);
  const radioName = useId();
  const [mode, setMode] = useState<"pick" | "edit">("pick");
  const [error, setError] = useState<string | null>(null);
  const mics = status.microphones;
  const ranking = mics?.ranking ?? [AUTO];
  const devices = mics?.devices ?? [];
  const serverChecked = mics?.current_item ?? ranking[0] ?? AUTO;
  const [checked, setChecked] = useState(serverChecked);
  const physical = sortByRanking(devices.filter((d) => !isOtherDevice(d)), ranking);
  const others = sortByRanking(devices.filter(isOtherDevice), ranking);
  const [othersOpen, setOthersOpen] = useState(() => others.some((d) => d.name === serverChecked));
  const first = ranking[0] ?? AUTO;
  // 同名裝置本來就會以停用列出現；這裡只補「完全沒接上」的第一順位。
  const firstMissing = first !== AUTO && !devices.some((d) => d.name === first);
  const canReorder = ranking.filter((item) => item !== AUTO).length >= 2;
  const autoNow = checked === AUTO && mics?.current_item === AUTO ? `目前：${mics.current_device ?? "系統預設"}` : undefined;

  // 後端（選單列、別處）改了就跟上。
  useEffect(() => setChecked(serverChecked), [serverChecked]);

  // 測試指令依序送出：先停再開不能被後端調換順序。
  const testQueue = useRef<Promise<unknown>>(Promise.resolve());
  const queueTest = (command: "mic_test_start" | "mic_test_stop") => {
    // 持續模式：首次設定的測試聽到聲音就放掉裝置，這裡要一直顯示音量。
    const args = command === "mic_test_start" ? { continuous: true } : undefined;
    testQueue.current = testQueue.current.then(() => invoke(command, args)).catch(() => undefined);
  };
  const testable = !microphoneBlocked(status) && status.dictation_state === "idle";
  // 測試是否應該在跑：關窗、切到編輯順序後才回來的 set_input_device 不可再重開測試。
  const testing = useRef(false);
  // 後端照開始當下的設定開麥克風；記下那時是哪一支（undefined＝剛在這裡換過，等狀態更新再記）。
  const device = mics?.current_device ?? null;
  const latestDevice = useRef(device);
  const measuring = useRef<string | null | undefined>(null);
  useEffect(() => { latestDevice.current = device; });
  const startTest = (justPicked = false) => {
    // 視窗不在前景就不開：失焦時後端已放掉麥克風，在別的 App 聽寫完也不可在背景重開；
    // 回到視窗由 focus 監聽接著量。
    if (!document.hasFocus()) return;
    measuring.current = justPicked ? undefined : latestDevice.current;
    queueTest("mic_test_start");
  };
  useEffect(() => {
    if (mode !== "pick" || !testable) return;
    testing.current = true;
    startTest();
    const resume = () => { if (testing.current) startTest(); };
    window.addEventListener("focus", resume);
    return () => { testing.current = false; window.removeEventListener("focus", resume); queueTest("mic_test_stop"); };
    // startTest 只碰 ref 與測試佇列，每次 render 重建不影響；只依模式與能不能測重跑。
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [mode, testable]);

  // 開著視窗時插拔讓「自動」改選別支、從選單列換：後端測試還在量舊的那支，改量新的。
  // 每次狀態更新都跑（不只裝置變了）：在這裡換過裝置後，用下一次狀態記下量的是哪一支。
  useEffect(() => {
    if (!testing.current || !document.hasFocus()) return;
    const now = mics?.current_device ?? null;
    if (measuring.current === undefined) { measuring.current = now; return; }
    if (measuring.current === now) return;
    queueTest("mic_test_stop");
    startTest();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [mics]);

  const pick = async (item: string) => {
    if (item === checked && item === ranking[0]) return;
    const previous = checked;
    setChecked(item);
    setError(null);
    try {
      await invoke("set_input_device", { name: item === AUTO ? "" : item });
      onChanged();
      // 換裝置會停掉測試；重新開始讓收音條跟上新裝置。
      if (testing.current) startTest(true);
    } catch (reason) {
      setChecked(previous);
      setError(String(reason));
    }
  };

  const switchMode = (next: "pick" | "edit") => {
    setError(null);
    setMode(next);
    requestAnimationFrame(() => headingRef.current?.focus());
  };

  const option = (item: string, extra?: string, disabled = false, why?: string) => {
    const name = item === AUTO ? "自動（建議）" : item;
    const id = `${radioName}-${encodeURIComponent(item)}`;
    return <label key={item} className={`mic-option ${checked === item ? "checked" : ""} ${disabled ? "disabled" : ""}`} title={why}>
      {/* 用 onClick：已勾選（目前退回使用）的那支也要能點一下排到第一。 */}
      <input type="radio" name={radioName} value={item} aria-labelledby={`${id}-name`} aria-describedby={extra ? `${id}-extra` : undefined} checked={checked === item} disabled={disabled} onChange={() => undefined} onClick={() => void pick(item)} />
      <span className="mic-option-name" id={`${id}-name`}>{name}</span>
      {extra && <span className="mic-option-extra" id={`${id}-extra`}>{extra}</span>}
    </label>;
  };

  return <dialog ref={dialog} className="dictionary-dialog mic-picker no-drag" aria-labelledby="mic-picker-title"
    onKeyDown={(event) => event.stopPropagation()}
    onCancel={(event) => { event.preventDefault(); event.stopPropagation(); onClose(); }}
    onClick={(event) => { if (clickedOutside(event)) onClose(); }}>
    <h2 id="mic-picker-title" ref={headingRef} tabIndex={-1}>{mode === "pick" ? "選擇麥克風" : "編輯順序"}</h2>
    <p className="mic-picker-sub">{mode === "pick" ? "說話時下面的條沒有動，就換一支。" : "開始錄音時，用最上面一支已接上的。拖曳調整。"}</p>
    {error && <p className="config-error" role="alert">{error}</p>}
    {mode === "pick" ? <>
      <div className="mic-options" role="radiogroup" aria-label="麥克風">
        {option(AUTO, autoNow)}
        {firstMissing && option(first, "未連接", true)}
        {physical.map((d) => option(d.name, undefined, d.ambiguous, d.ambiguous ? "有兩個同名裝置，分不出是哪一支" : undefined))}
        {others.length > 0 && <>
          <button type="button" className="mic-others-toggle" aria-expanded={othersOpen} onClick={() => setOthersOpen((open) => !open)}>
            <span className="mic-others-chev" aria-hidden>▸</span>其他裝置（{others.length}）
          </button>
          {othersOpen && others.map((d) => option(d.name, undefined, d.ambiguous, d.ambiguous ? "有兩個同名裝置，分不出是哪一支" : undefined))}
        </>}
      </div>
      <div className="mic-picker-level">
        <span className="mic-picker-level-label">收音</span>
        <LevelBar level={mic.level} active={mic.active} />
      </div>
      {testable && !mic.active && mic.timed_out && <p className="mic-picker-note">測試已停止。<button type="button" className="text-button" onClick={() => startTest()}>再測一次</button></p>}
      <div className="mic-picker-actions">
        {canReorder && <button type="button" className="text-button" onClick={() => switchMode("edit")}>編輯順序…</button>}
        <button type="button" className="btn-primary" onClick={onClose}>完成</button>
      </div>
    </> : <>
      <MicrophoneOrder ranking={ranking} status={status} onChanged={onChanged} onError={setError} />
      <div className="mic-picker-actions">
        <button type="button" className="btn-primary" onClick={() => switchMode("pick")}>完成</button>
      </div>
    </>}
  </dialog>;
}

/** 編輯順序：整份排名（含「自動」與沒接上的裝置），拖曳或 Option＋上下鍵移動，存整份清單。 */
function MicrophoneOrder({ ranking, status, onChanged, onError }: {
  ranking: string[];
  status: Status;
  onChanged: () => void;
  onError: (message: string) => void;
}) {
  const [order, setOrder] = useState(ranking);
  const dragging = useRef<null | { item: string; start: string[] }>(null);
  const [draggingItem, setDraggingItem] = useState<string | null>(null);
  const rowRefs = useRef(new Map<string, HTMLLIElement>());
  const refocus = useRef<string | null>(null);
  const saving = useRef(false);
  const serverKey = ranking.join("\u001f");
  const devices = status.microphones?.devices ?? [];

  useEffect(() => {
    if (!dragging.current && !saving.current) setOrder(serverKey.split("\u001f"));
  }, [serverKey]);
  // 鍵盤移動後焦點留在同一列。
  useEffect(() => {
    if (!refocus.current) return;
    rowRefs.current.get(refocus.current)?.focus();
    refocus.current = null;
  });

  const save = async (next: string[], previous: string[] = order) => {
    setOrder(next);
    saving.current = true;
    try {
      await invoke("set_microphone_ranking", { ranking: next });
      onChanged();
    } catch (reason) {
      setOrder(previous);
      onError(String(reason));
    } finally {
      saving.current = false;
    }
  };

  const onRowKey = (e: React.KeyboardEvent, item: string) => {
    if (e.target !== e.currentTarget || (e.key !== "ArrowUp" && e.key !== "ArrowDown")) return;
    e.preventDefault();
    const from = order.indexOf(item), delta = e.key === "ArrowUp" ? -1 : 1;
    if (!e.altKey) { rowRefs.current.get(order[from + delta])?.focus(); return; }
    const to = from + delta;
    if (to < 0 || to >= order.length) return;
    refocus.current = item;
    void save(move(order, from, to));
  };

  const onPointerDown = (e: React.PointerEvent, item: string) => {
    if (e.button !== 0) return;
    dragging.current = { item, start: order };
    setDraggingItem(item);
    try { (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId); } catch { /* 合成事件沒有 pointer id */ }
  };
  const onPointerMove = (e: React.PointerEvent) => {
    const d = dragging.current;
    if (!d) return;
    e.preventDefault();
    let target = order.length - 1;
    for (let i = 0; i < order.length; i++) {
      const rect = rowRefs.current.get(order[i])?.getBoundingClientRect();
      if (rect && e.clientY < rect.top + rect.height / 2) { target = i; break; }
    }
    const current = order.indexOf(d.item);
    if (target !== current) setOrder(move(order, current, target));
  };
  const endDrag = () => {
    const d = dragging.current;
    if (!d) return;
    dragging.current = null;
    setDraggingItem(null);
    if (order.join("\u001f") !== d.start.join("\u001f")) void save(order, d.start);
  };

  return <ul className={`mic-order ${draggingItem ? "grabbing" : ""}`} aria-label="麥克風順序" onPointerMove={onPointerMove} onPointerUp={endDrag} onPointerCancel={endDrag}>
    {order.map((item) => {
      const device = devices.find((d) => d.name === item);
      const missing = item !== AUTO && (!device || device.ambiguous);
      const name = itemName(item);
      return <li key={item} tabIndex={0} aria-label={`${name}${missing ? "，未連接" : ""}。按 Option 加上下鍵調整順序`}
        className={`mic-order-row ${missing ? "missing" : ""} ${draggingItem === item ? "dragging" : ""}`}
        ref={(el) => { if (el) rowRefs.current.set(item, el); else rowRefs.current.delete(item); }}
        onKeyDown={(e) => onRowKey(e, item)} onPointerDown={(e) => { if (!(e.target as HTMLElement).closest("button")) onPointerDown(e, item); }}>
        <span className="mic-order-grip" aria-hidden><GripIcon /></span>
        <span className="mic-order-name">{name}</span>
        {missing && <>
          <span className="mic-order-state">{device?.ambiguous ? "有同名裝置" : "未連接"}</span>
          <button type="button" className="mic-order-remove" aria-label={`移除 ${name}`} onClick={() => void save(order.filter((x) => x !== item))}>移除</button>
        </>}
      </li>;
    })}
  </ul>;
}
