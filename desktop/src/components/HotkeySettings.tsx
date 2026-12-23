import HotkeyPresetMenu from "./HotkeyPresetMenu";
import { invoke } from "@tauri-apps/api/core";
import { Fragment, useEffect, useRef, useState, type KeyboardEvent } from "react";
import type { Status } from "../types";
import { Hotkey, Row, Section } from "../ui";
import { keyName } from "../hotkeyText";
import { TARGET_LANGUAGE_NAMES } from "../languages";
import { ACTION_DEFAULTS, hotkeyConflict, isFnOnly, sameCombo, type HotkeyAction } from "../hotkeySettings";
import FnKeyNote from "./FnKeyNote";

// 順序跟首頁快捷鍵卡一致：聽寫、翻譯、改寫，再來是補救用的兩個。
const LABELS: Record<HotkeyAction, string> = { hotkey: "聽寫", translate_hotkey: "翻譯", rewrite_hotkey: "改寫選取文字", paste_last_hotkey: "貼上上一筆", revert_raw_hotkey: "換回原文" };
// 每個功能自己的常用組合。Fn、F5、右側修飾鍵這類「按住說話」的鍵只給聽寫，其他功能給不容易撞到的組合鍵。
const PRESETS: Record<HotkeyAction, string[]> = {
  hotkey: ["Fn", "OptRight", "CmdRight", "F5", "Opt+Shift+C"],
  translate_hotkey: ["Ctrl+Opt+T", "Ctrl+Shift+T"],
  rewrite_hotkey: ["Ctrl+Opt+Space", "Ctrl+Opt+R"],
  paste_last_hotkey: ["Ctrl+Cmd+V", "Ctrl+Opt+V"],
  revert_raw_hotkey: ["Ctrl+Cmd+Z", "Ctrl+Opt+Z"],
};
const presetLabel = (key: string) => key === "OptRight" ? "右 Option" : key === "CmdRight" ? "右 Command" : key.split("+").map(keyName).join(" + ");
const HELP: Record<HotkeyAction, string> = { hotkey: "按住說話、放開貼上；輕點進入免持。", paste_last_hotkey: "把最近結果或保留文字貼到目前游標。", revert_raw_hotkey: "安全替換上一筆結果；無法替換時複製原文。", rewrite_hotkey: "先選取文字，再按住說出改寫要求。", translate_hotkey: "按住說話，放開後翻譯並貼上。" };
const fromStatus = (status: Status) => ({ hotkey: status.hotkey, paste_last_hotkey: status.paste_last_hotkey ?? ACTION_DEFAULTS.paste_last_hotkey, revert_raw_hotkey: status.revert_raw_hotkey ?? ACTION_DEFAULTS.revert_raw_hotkey, rewrite_hotkey: status.rewrite_hotkey ?? ACTION_DEFAULTS.rewrite_hotkey, translate_hotkey: status.translate_hotkey ?? ACTION_DEFAULTS.translate_hotkey });
function recordedCombo(event: KeyboardEvent): string {
  const parts = [event.ctrlKey && "Ctrl", event.altKey && "Opt", event.shiftKey && "Shift", event.metaKey && "Cmd"].filter(Boolean) as string[];
  if (!["Control", "Alt", "Shift", "Meta"].includes(event.key)) parts.push(event.code.startsWith("Key") ? event.code.slice(3) : event.code.startsWith("Digit") ? event.code.slice(5) : event.key === " " ? "Space" : event.key);
  return parts.join("+");
}
export default function HotkeySettings({ status, refresh, onToast, actions = Object.keys(LABELS) as HotkeyAction[], title = "快捷鍵", showLanguage = true }: {
  status: Status; refresh: () => void; onToast: (message: string) => void;
  /** 只顯示部分快捷鍵（首次設定只放聽寫）；預設全部。 */
  actions?: HotkeyAction[]; title?: string; showLanguage?: boolean;
}) {
  const [combos, setCombos] = useState(fromStatus(status));
  const [recording, setRecording] = useState<HotkeyAction | null>(null);
  const candidate = useRef("");
  const [preview, setPreview] = useState("");
  const [saving, setSaving] = useState<HotkeyAction | null>(null);
  const [error, setError] = useState<{ action: HotkeyAction; message: string } | null>(null);
  // Polling unrelated status fields must not overwrite a recording or pending save.
  // eslint-disable-next-line react-hooks/exhaustive-deps
  useEffect(() => { setCombos(fromStatus(status)); }, [status.hotkey, status.paste_last_hotkey, status.revert_raw_hotkey, status.rewrite_hotkey, status.translate_hotkey]);
  const save = async (action: HotkeyAction, combo: string) => {
    setRecording(null);
    if (hotkeyConflict({ ...combos, [action]: combo })) { setError({ action, message: "快捷鍵衝突，請選其他組合。" }); return; }
    if (action === "hotkey" && !combo.trim()) return;
    setSaving(action); setError(null);
    try { await invoke("set_action_hotkey", { action, combo }); setCombos((current) => ({ ...current, [action]: combo })); refresh(); onToast("快捷鍵已更新"); }
    catch (reason) { setError({ action, message: String(reason) }); }
    finally { setSaving(null); }
  };
  const cancel = () => { setRecording(null); candidate.current = ""; setPreview(""); };
  const ordered = (Object.keys(LABELS) as HotkeyAction[]).filter((action) => actions.includes(action));
  // 翻譯目標語言跟著翻譯快捷鍵；沒有翻譯那列時放在最後。
  const languageAfter = ordered.includes("translate_hotkey") ? "translate_hotkey" : ordered[ordered.length - 1];
  const languageRow = <Row label="翻譯目標語言" sub="開始錄音時固定本次語言。">
    <select className="select no-drag" aria-label="翻譯目標語言" value={status.target_language ?? "en"} onChange={(event) => void invoke("set_target_language", {language:event.target.value}).then(() => {refresh(); onToast("翻譯語言已更新");}).catch((reason) => setError({action:"translate_hotkey",message:String(reason)}))}>
      {Object.entries(TARGET_LANGUAGE_NAMES).map(([value,label]) => <option key={value} value={value}>{label}</option>)}
    </select>
  </Row>;
  return <>
    <Section title={title}>{ordered.map((action) => <Fragment key={action}><div>
      <Row label={LABELS[action]} sub={HELP[action]}><div className="hotkey-setting-controls">
        <button className={`hotkey-recorder btn ${recording === action ? "recording" : ""}`} aria-label={`${LABELS[action]}快捷鍵`} data-tooltip={recording === action || saving !== null ? undefined : "更改快捷鍵"} aria-pressed={recording === action} disabled={saving !== null}
          onClick={() => { candidate.current = ""; setPreview(""); setError(null); setRecording(recording === action ? null : action); }}
          onBlur={() => { if (recording === action) cancel(); }}
          onKeyDown={(event) => {
            if (recording !== action) return;
            if (event.key === "Tab") { cancel(); return; }
            event.preventDefault(); event.stopPropagation();
            if (event.key === "Escape") { cancel(); return; }
            if (event.key === "Enter") { if (candidate.current) void save(action, candidate.current); return; }
            if (!event.repeat) { candidate.current = recordedCombo(event); setPreview(candidate.current); }
          }}
          onKeyUp={(event) => { if (recording === action) { event.preventDefault(); event.stopPropagation(); if (candidate.current) void save(action, candidate.current); } }}>
          {recording === action ? preview ? <Hotkey combo={preview} symbols /> : <span className="hotkey-recording-hint">按下新的按鍵 · Esc 取消</span> : saving === action ? "儲存中…" : combos[action]?.trim() ? <Hotkey combo={combos[action]} symbols /> : "已關閉"}
        </button>
        <HotkeyPresetMenu label={LABELS[action]} disabled={saving !== null} onSelect={(combo) => save(action, combo)} presets={[
          ...[ACTION_DEFAULTS[action], ...PRESETS[action]].filter((key, index, all) => all.findIndex((other) => sameCombo(other, key)) === index).map((key) => ({ value: key, label: presetLabel(key), current: sameCombo(key, combos[action] ?? "") })),
          ...(action !== "hotkey" ? [{ value: "", label: "關閉", current: !combos[action]?.trim() }] : []),
        ]} />
      </div></Row>
      {action === "hotkey" && isFnOnly(combos.hotkey) && <FnKeyNote className="hotkey-fn-note" onOpenSettings={() => void invoke("open_keyboard_settings").catch((reason) => setError({ action, message: String(reason) }))} />}
      {status.hotkey_disabled_actions?.filter((item) => item.action === action).map((item) => <p key={item.message} className="config-error" role="status">{item.message}</p>)}
      {error?.action === action && <p className="config-error" role="alert">{error.message}</p>}
    </div>{showLanguage && action === languageAfter && languageRow}</Fragment>)}</Section>
  </>;
}
