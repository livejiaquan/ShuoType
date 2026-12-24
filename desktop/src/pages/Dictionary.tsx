import { useCallback, useEffect, useRef, useState } from "react";
import type { ReactNode, RefObject } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { asCommandError, type DictEntry, type DictationEvent } from "../types";
import { SearchIcon } from "../ui";
import SearchField from "../components/SearchField";
import { useFindShortcut } from "../useFindShortcut";
import { IMPORT_LIMIT, IMPORT_SKIP_REASON_TEXT, parseDictionaryImport, VOCABULARY_LIMIT } from "../dictionaryImport";
import type { ImportItem, ImportPreview } from "../dictionaryImport";
import { useModal } from "../dialogs";
import "../styles/dictionary.css";

interface LearnedTerm { from: string; term: string; observations: number; active: boolean; dismissed: boolean }
interface Learning { enabled: boolean; terms: LearnedTerm[] }
type Item = { id: string; label: string; kind: "vocabulary" | "replacement" | "learned"; term: string; from?: string; pending?: boolean };

function SelectionIcon({ checked, mixed = false }: { checked: boolean; mixed?: boolean }) {
  return <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" aria-hidden="true"><rect x="2" y="2" width="12" height="12" rx="2" />{checked ? <path d="m4.5 8 2.5 2.5 4.5-5" /> : mixed ? <path d="M4.5 8h7" /> : null}</svg>;
}

/** 固定替換顯示成「聽成的寫法（淡色）→ 正確的詞」，一眼和一般詞分開。 */
function WordLabel({ item }: { item: Item }) {
  if (item.kind !== "replacement") return <span className="dictionary-term" title={item.label}>{item.label}</span>;
  return <span className="dictionary-term" title={`聽成「${item.from}」時改成「${item.term}」`}><span className="dictionary-from">{item.from}</span><span className="dictionary-arrow" aria-hidden="true">→</span>{item.term}</span>;
}

/**
 * 每格只有一個 ⋯：選單裡放這個詞能做的事。
 * 選取模式時改成整格可點、左側顯示勾選框（同 Finder／照片的選取）。
 */
function DictionaryWord({ item, selecting, selected, busy, menuOpen, onMenu, onToggle, children }: {
  item: Item; selecting: boolean; selected: boolean; busy: boolean; menuOpen: boolean;
  onMenu: (open: boolean) => void; onToggle: () => void; children: (trigger: RefObject<HTMLButtonElement | null>) => ReactNode;
}) {
  const trigger = useRef<HTMLButtonElement>(null);
  const anchor = useRef<HTMLDivElement>(null);
  return <article className={`dictionary-cell ${selected ? "selected" : ""} ${menuOpen ? "menu-open" : ""}`} aria-label={item.label} onClick={selecting ? (event) => { if (!(event.target as HTMLElement).closest("button")) onToggle(); } : undefined}>
    {selecting && <button className="dictionary-select" disabled={busy} aria-label={`選取「${item.label}」`} aria-pressed={selected} onClick={onToggle}><SelectionIcon checked={selected} /></button>}
    {item.kind === "learned" && <span className="learned-icon" aria-hidden="true">✦</span>}
    <WordLabel item={item} />
    {item.pending && <small>待確認</small>}
    {!selecting && <div className="phase-b-menu-anchor dictionary-more" ref={anchor}
      onBlur={(event) => { const next = event.relatedTarget as Node | null; if (menuOpen && next && !anchor.current?.contains(next)) onMenu(false); }}
      onKeyDown={(event) => { if (event.key === "Escape" && menuOpen) { event.preventDefault(); event.stopPropagation(); onMenu(false); trigger.current?.focus(); } }}>
      <button ref={trigger} className="dictionary-more-button" disabled={busy} aria-label={`「${item.label}」的選項`} title="更多" aria-haspopup="true" aria-expanded={menuOpen} onClick={() => onMenu(!menuOpen)}>⋯</button>
      {menuOpen && <div className="phase-b-menu" onClick={(event) => { if ((event.target as HTMLElement).closest("button")) onMenu(false); }}>{children(trigger)}</div>}
    </div>}
  </article>;
}

/** 單筆與批次移除共用：自動學到的詞要說清楚「不再學習」。 */
function RemoveWordsDialog({ items, opener, fallbackFocus, busy, onClose, onConfirm }: { items: Item[]; opener: HTMLElement | null; fallbackFocus: HTMLElement | null; busy: boolean; onClose: () => void; onConfirm: () => void }) {
  const dialog = useModal(opener, fallbackFocus);
  const single = items.length === 1 ? items[0] : null;
  const learned = items.filter((item) => item.kind === "learned").length;
  const title = single ? (single.kind === "learned" ? `移除並不再學習「${single.term}」？` : `移除「${single.label}」？`) : `移除 ${items.length} 個詞？`;
  const description = single
    ? (single.kind === "learned" ? "之後聽寫時不會再自動加入這個詞。" : "這個詞會從字典移除，無法復原。")
    : learned ? "所選的詞將永久移除，無法恢復；自動學到的詞之後也不會再學。" : "所選的詞將永久移除，無法恢復。";
  return <dialog ref={dialog} className="dictionary-dialog no-drag" aria-labelledby="delete-words-title" aria-describedby="delete-words-description" onCancel={(event) => { event.preventDefault(); if (!busy) onClose(); }}>
    <h2 id="delete-words-title">{title}</h2>
    <p id="delete-words-description">{description}</p>
    <div className="service-actions"><button className="btn" autoFocus disabled={busy} onClick={onClose}>取消</button><button className="btn danger-quiet" disabled={busy} onClick={onConfirm}>移除</button></div>
  </dialog>;
}

/** 新增或編輯一個詞。勾「常被聽錯，要自動改正」後欄位變成「常被聽成／應該是」。 */
function WordDialog({ entry, opener, onClose, onSave, busy, error }: {
  entry: DictEntry | null; opener: HTMLElement | null; onClose: () => void; onSave: (term: string, from: string) => void; busy: boolean; error: string;
}) {
  const dialog = useModal(opener);
  const [term, setTerm] = useState(entry?.to ?? "");
  const [from, setFrom] = useState(entry?.from ?? "");
  const [fixing, setFixing] = useState(entry !== null);
  const source = fixing ? from.trim() : "";
  return <dialog ref={dialog} className="dictionary-dialog dictionary-word-dialog no-drag" aria-labelledby="word-dialog-title" onCancel={(event) => { event.preventDefault(); if (!busy) onClose(); }}>
    <form onSubmit={(event) => { event.preventDefault(); if (term.trim() && source !== term.trim() && !busy) onSave(term.trim(), source); }}>
      <h2 id="word-dialog-title">{entry ? "編輯詞" : "新增詞"}</h2>
      {fixing ? <>
        <label>常被聽成<input className="select" autoFocus={!entry || undefined} value={from} maxLength={200} disabled={busy} placeholder="例如：說太普" onChange={(event) => setFrom(event.target.value)} /></label>
        <label>應該是<input className="select" autoFocus={entry ? true : undefined} value={term} maxLength={200} disabled={busy} placeholder="例如：ShuoType" onChange={(event) => setTerm(event.target.value)} /></label>
      </> : <label>詞<input className="select" autoFocus value={term} maxLength={200} disabled={busy} onChange={(event) => setTerm(event.target.value)} /></label>}
      {!entry && <label className="dictionary-check"><input type="checkbox" checked={fixing} disabled={busy} onChange={(event) => setFixing(event.target.checked)} />常被聽錯，要自動改正</label>}
      <p className="helper-text">{fixing ? "在本機把聽錯的寫法改成正確的詞，下次聽寫生效。" : "會當作提示，送給有開啟字典詞彙的雲端辨識服務。"}</p>
      {error && <p className="config-error" role="alert">{error}</p>}
      <div className="service-actions"><button type="button" className="btn" disabled={busy} onClick={onClose}>取消</button><button className="btn-primary" disabled={busy || !term.trim() || term.trim() === source}>{busy ? "儲存中…" : "儲存"}</button></div>
    </form>
  </dialog>;
}

/** 選好檔案後的預覽：確認才寫入。 */
function ImportDialog({ preview: importPreview, opener, onClose, onImport, terms, rules, busy, error }: {
  preview: ImportPreview; opener: HTMLElement | null; onClose: () => void; onImport: (items: ImportItem[]) => void;
  terms: string[]; rules: DictEntry[]; busy: boolean; error: string;
}) {
  const dialog = useModal(opener);
  const summary = useRef<HTMLParagraphElement>(null);
  useEffect(() => { summary.current?.focus(); }, []);
  const existingWords = new Set(terms.map((term) => term.trim()));
  const existingSources = new Set(rules.map((rule) => rule.from.trim()));
  // Keep the original accepted set: partial success must not admit previously over-limit rows.
  const preview = { ...importPreview, items: importPreview.items.filter((item) => item.kind === "vocabulary" ? !existingWords.has(item.term) : !existingSources.has(item.from)) };
  const wordCount = preview.items.filter((item) => item.kind === "vocabulary").length;
  const ruleCount = preview.items.length - wordCount;
  return <dialog ref={dialog} className="dictionary-dialog no-drag" aria-labelledby="import-dialog-title" onCancel={(event) => { event.preventDefault(); if (!busy) onClose(); }}>
    <h2 id="import-dialog-title">從檔案匯入</h2>
    <p ref={summary} tabIndex={-1}>{preview.items.length ? `將新增 ${wordCount} 個詞、${ruleCount} 組自動改正` : "沒有可新增的項目"}</p>
    {preview.skipped.some((item) => item.reason === "over_limit") && <p className="helper-text">每次最多 {IMPORT_LIMIT} 個項目；詞彙總數最多 {VOCABULARY_LIMIT.toLocaleString("en-US")} 個（目前 {terms.length} 個）。</p>}
    {preview.items.length > 0 && <ul className="dictionary-import-list" aria-label="將新增的前 10 筆">{preview.items.slice(0, 10).map((item, index) => <li key={index}>{item.kind === "vocabulary" ? item.term : `${item.from} → ${item.to}`}</li>)}</ul>}
    {preview.skipped.length > 0 && <details><summary>略過 {preview.skipped.length} 筆</summary><ul className="dictionary-import-list" aria-label="略過項目">{preview.skipped.map((item, index) => {
      const chars = [...item.line];
      return <li key={index}>{chars.slice(0, 40).join("")}{chars.length > 40 ? "…" : ""} — {IMPORT_SKIP_REASON_TEXT[item.reason]}</li>;
    })}</ul></details>}
    {error && <p className="config-error" role="alert">{error}</p>}
    <div className="service-actions"><button type="button" className="btn" disabled={busy} onClick={onClose}>取消</button><button type="button" className="btn-primary" disabled={busy || preview.items.length === 0} onClick={() => onImport(preview.items)}>{busy ? "匯入中…" : "匯入"}</button></div>
  </dialog>;
}

/** 檔案必須是純文字（CSV／TXT）；其他類型或含控制字元的內容視為讀不了。 */
async function readImportText(file: File): Promise<string> {
  const textType = file.type.startsWith("text/") || file.type === "application/csv";
  if (file.type ? !textType : !/\.(csv|txt)$/i.test(file.name)) throw new Error("not text");
  const text = await file.text();
  if ([...text].some((char) => {
    const code = char.codePointAt(0)!;
    return (code < 32 && !["\r", "\n", "\t"].includes(char)) || (code >= 127 && code <= 159);
  })) throw new Error("not text");
  return text;
}

/** 匯入時個人詞彙已儲存、固定替換失敗：錯誤訊息須說明哪部分已生效。 */
class PartialSaveError extends Error {}
/** 重試也不會成功的錯誤（例如詞彙已達上限）：直接告訴使用者原因，不叫他再試一次。 */
class UserFacingError extends Error {}

const FULL_TEXT = `詞彙已達 ${VOCABULARY_LIMIT.toLocaleString("en-US")} 個上限，請先移除不用的詞再新增。`;

/** 後端以 `code` 分類錯誤（set_vocabulary／set_dictionary 回 CommandError）：驗證錯誤直接說原因，其他（寫檔失敗等）才請他再試一次。 */
function dictionaryErrorText(reason: unknown): string {
  if (reason instanceof PartialSaveError || reason instanceof UserFacingError) return reason.message;
  const error = asCommandError(reason);
  if (error?.code === "vocabulary_limit") return FULL_TEXT;
  if (error?.code === "rule_conflict") return error.message;
  return "變更未能儲存，請再試一次。";
}

export default function Dictionary({ onOpenLearning }: { onOpenLearning: () => void }) {
  const [terms, setTerms] = useState<string[]>([]);
  const [rules, setRules] = useState<DictEntry[]>([]);
  const [learning, setLearning] = useState<Learning | null>(null);
  const [ready, setReady] = useState(false);
  const [filter, setFilter] = useState("all");
  const [searchOpen, setSearchOpen] = useState(false);
  const [searchFocus, setSearchFocus] = useState(0);
  const searchToggle = useRef<HTMLButtonElement>(null);
  const [query, setQuery] = useState("");
  const [dialog, setDialog] = useState<{ entry: DictEntry | null; opener: HTMLElement | null } | null>(null);
  const [importing, setImporting] = useState<{ preview: ImportPreview; opener: HTMLElement | null } | null>(null);
  const [reading, setReading] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  // 讀取失敗才提供「重試」；儲存失敗、檔案讀不了按重新讀取沒有意義。
  const [errorKind, setErrorKind] = useState<"load" | "save">("load");
  const [message, setMessage] = useState("");
  const [selectedIds, setSelectedIds] = useState<Set<string>>(() => new Set());
  const [menuId, setMenuId] = useState<string | null>(null);
  const [deleteConfirmation, setDeleteConfirmation] = useState<{ items: Item[]; opener: HTMLElement | null; fallbackFocus: HTMLElement | null } | null>(null);
  const gate = useRef(false);
  const addButton = useRef<HTMLButtonElement>(null);
  const fileInput = useRef<HTMLInputElement>(null);
  const importButton = useRef<HTMLElement | null>(null);
  const readVersion = useRef(0);
  const version = useRef(0);
  const modalOpen = Boolean(dialog || importing || deleteConfirmation);
  const reload = useCallback(async () => {
    if (gate.current) return;
    const token = ++version.current;
    try {
      const [vocabulary, dictionary, learned] = await Promise.all([
        invoke<string[]>("get_vocabulary"), invoke<DictEntry[]>("get_dictionary"), invoke<Learning>("get_edit_learning"),
      ]);
      if (token !== version.current) return;
      setTerms(vocabulary); setRules(dictionary); setLearning(learned); setReady(true); setError("");
      const ids = new Set([...vocabulary.map((term) => `v-${term}`), ...dictionary.map((rule) => `r-${rule.from}`), ...learned.terms.filter((term) => !term.dismissed).map((term) => `l-${term.term}`)]);
      setSelectedIds((selected) => new Set([...selected].filter((id) => ids.has(id))));
    } catch { if (token === version.current) { setError("無法讀取字典，請重試。"); setErrorKind("load"); } }
  }, []);
  const invalidate = useCallback(() => { ++version.current; }, []);
  useEffect(() => {
    void reload();
    return invalidate;
  }, [reload, invalidate]);
  useEffect(() => () => { ++readVersion.current; }, []);
  useEffect(() => {
    // 字典只會在聽寫後（自動學習）或從別處（選單列、設定）改變：
    // 聽寫結束、修正學習學到新詞（貼上後才在背景觀察，聽寫結束時還沒學到）
    // 或視窗重新取得焦點時才重讀，不輪詢。對話框或錯誤開著時保留草稿與錯誤訊息。
    if (modalOpen || error) return;
    let disposed = false;
    const refresh = () => { if (!disposed && document.visibilityState === "visible") void reload(); };
    const unlisten = listen<DictationEvent>("dictation-status", ({ payload }) => { if (payload.phase === "finished") refresh(); }).catch(() => null);
    const unlistenLearned = listen("dictionary-changed", refresh).catch(() => null);
    window.addEventListener("focus", refresh);
    document.addEventListener("visibilitychange", refresh);
    return () => {
      disposed = true;
      window.removeEventListener("focus", refresh);
      document.removeEventListener("visibilitychange", refresh);
      void unlisten.then((stop) => stop?.());
      void unlistenLearned.then((stop) => stop?.());
    };
  }, [reload, modalOpen, error]);
  // 點選單外面就收起來（同 macOS 選單）。
  useEffect(() => {
    if (!menuId) return;
    const close = (event: PointerEvent) => { if (!(event.target as Element | null)?.closest?.(".dictionary-cell.menu-open")) setMenuId(null); };
    document.addEventListener("pointerdown", close);
    return () => document.removeEventListener("pointerdown", close);
  }, [menuId]);
  const change = async (operation: () => Promise<unknown>, feedback: string) => {
    if (gate.current) return;
    gate.current = true; ++version.current; setBusy(true); setError(""); setMessage("");
    try { await operation(); setDialog(null); setImporting(null); setMessage(feedback); }
    catch (reason) { setError(dictionaryErrorText(reason)); setErrorKind("save"); }
    finally { gate.current = false; setBusy(false); }
  };
  const save = (term: string, from: string) => void change(async () => {
    if (from) {
      // Editing a source must remove its previous rule in the same backend mutation.
      const next = rules.filter((rule) => rule.from !== from && rule.from !== dialog?.entry?.from);
      next.push({ from, to: term });
      await invoke("set_dictionary", { entries: next }); setRules(next);
    } else if (dialog?.entry) {
      throw new UserFacingError("請填入常被聽成的寫法。");
    } else {
      const next = [...new Set([...terms, term])];
      if (next.length > VOCABULARY_LIMIT) throw new UserFacingError(FULL_TEXT);
      await invoke("set_vocabulary", { terms: next }); setTerms(next);
    }
    setSelectedIds(new Set());
  }, "已儲存，下次聽寫生效。");
  const pickFile = (opener: HTMLElement) => {
    if (busy || reading) return;
    importButton.current = opener;
    fileInput.current?.click();
  };
  const readFile = async (file: File | undefined) => {
    if (!file || busy) return;
    const token = ++readVersion.current;
    setReading(true); setError(""); setMessage("");
    try {
      const text = await readImportText(file);
      if (token === readVersion.current) setImporting({ preview: parseDictionaryImport(text, terms, rules, (learning?.terms ?? []).filter((term) => term.active && !term.dismissed).map((term) => term.term)), opener: importButton.current });
    } catch { if (token === readVersion.current) { setError("無法讀取這個檔案"); setErrorKind("save"); } }
    finally { if (token === readVersion.current) setReading(false); }
  };
  const importItems = (items: ImportItem[]) => {
    if (!items.length) return;
    void change(async () => {
      const words = items.filter((item) => item.kind === "vocabulary").map((item) => item.term);
      const entries = items.filter((item) => item.kind === "replacement").map(({ from, to }) => ({ from, to }));
      if (words.length) {
        const next = [...terms, ...words];
        await invoke("set_vocabulary", { terms: next }); setTerms(next);
      }
      if (entries.length) {
        const next = [...rules, ...entries];
        try { await invoke("set_dictionary", { entries: next }); setRules(next); }
        catch (reason) {
          // The existing commands are separate writes; retain the first success for a safe retry
          // and tell the user which half was saved.
          if (!words.length) throw reason;
          throw new PartialSaveError(`已匯入 ${words.length} 個詞；自動改正未能儲存，請再試一次。`);
        }
      }
      setSelectedIds(new Set());
    }, `已匯入 ${items.length} 個項目`);
  };
  const removeItems = async (targets: Item[]) => {
    const removed = (entries: Item[]) => setSelectedIds((selected) => {
      const next = new Set(selected);
      entries.forEach((item) => next.delete(item.id));
      return next;
    });
    const vocabulary = targets.filter((item) => item.kind === "vocabulary");
    const replacements = targets.filter((item) => item.kind === "replacement");
    if (vocabulary.length) {
      const deleting = new Set(vocabulary.map((item) => item.term));
      const next = terms.filter((term) => !deleting.has(term));
      await invoke("set_vocabulary", { terms: next }); setTerms(next);
      removed(vocabulary);
    }
    if (replacements.length) {
      const deleting = new Set(replacements.map((item) => item.from));
      const next = rules.filter((rule) => !deleting.has(rule.from));
      await invoke("set_dictionary", { entries: next }); setRules(next);
      removed(replacements);
    }
    for (const item of targets.filter((item) => item.kind === "learned")) {
      setLearning(await invoke<Learning>("manage_learned_term", { term: item.term, action: "dismiss" }));
      removed([item]);
    }
  };
  const confirmRemove = (targets: Item[], opener: HTMLElement | null) => { ++version.current; setDeleteConfirmation({ items: targets, opener, fallbackFocus: addButton.current }); };
  const removeConfirmed = async () => {
    if (!deleteConfirmation || gate.current) return;
    const targets = deleteConfirmation.items;
    const single = targets.length === 1 ? targets[0] : null;
    const feedback = single ? (single.kind === "learned" ? `已移除「${single.term}」，之後不會再學。` : `已移除「${single.label}」`) : `已移除 ${targets.length} 個詞`;
    await change(() => removeItems(targets), feedback);
    setDeleteConfirmation(null);
  };
  const items: Item[] = [
    ...terms.map((term) => ({ id: `v-${term}`, label: term, term, kind: "vocabulary" as const })),
    ...rules.map((rule) => ({ id: `r-${rule.from}`, label: `${rule.from} → ${rule.to}`, term: rule.to, from: rule.from, kind: "replacement" as const })),
    ...(learning?.terms ?? []).filter((term) => !term.dismissed).map((term) => ({ id: `l-${term.term}`, label: term.term, term: term.term, from: term.from, pending: !term.active, kind: "learned" as const })),
  ];
  const filtered = items.filter((item) => (filter === "all" || (filter === "auto" ? item.kind === "learned" : item.kind !== "learned")) && `${item.label} ${item.from ?? ""}`.toLowerCase().includes(query.toLowerCase()));
  const selected = filtered.filter((item) => selectedIds.has(item.id));
  const selecting = selected.length > 0;
  const empty = ready && !error && items.length === 0;
  useFindShortcut(() => { setSearchOpen(true); setSearchFocus((n) => n + 1); }, !selecting);
  const allSelected = selecting && selected.length === filtered.length;
  const cancelSelection = () => { setSelectedIds(new Set()); addButton.current?.focus(); };
  // 選取模式按 Esc 取消選取（同 Finder）；有對話框開著時交給對話框處理。
  useEffect(() => {
    if (!selecting || modalOpen) return;
    const cancel = (event: KeyboardEvent) => { if (event.key === "Escape" && !event.defaultPrevented) { event.preventDefault(); setSelectedIds(new Set()); } };
    document.addEventListener("keydown", cancel);
    return () => document.removeEventListener("keydown", cancel);
  }, [selecting, modalOpen]);
  const toggleSelection = (id: string) => {
    if (gate.current) return;
    setMenuId(null);
    setSelectedIds((selected) => {
      const next = new Set(selected);
      if (next.has(id)) next.delete(id); else next.add(id);
      return next;
    });
  };
  const openWordDialog = (entry: DictEntry | null, opener: HTMLElement | null) => { setError(""); setDialog({ entry, opener }); };
  const menuItems = (item: Item, opener: RefObject<HTMLButtonElement | null>) => item.pending ? <>
    <button disabled={busy} onClick={() => void change(async () => { setLearning(await invoke<Learning>("manage_learned_term", { term: item.term, action: "accept" })); }, "已採用，下次聽寫生效。")}>採用</button>
    <button disabled={busy} onClick={() => void change(() => removeItems([item]), `已略過「${item.term}」，之後不會再學。`)}>略過</button>
  </> : <>
    {item.kind === "replacement" && <button disabled={busy} onClick={() => openWordDialog({ from: item.from!, to: item.term }, opener.current)}>編輯…</button>}
    <button disabled={busy} onClick={() => toggleSelection(item.id)}>選取</button>
    <button className="danger" disabled={busy} onClick={() => confirmRemove([item], opener.current)}>{item.kind === "learned" ? "移除並不再學習…" : "移除…"}</button>
  </>;
  const emptyState = () => {
    if (query) return <div className="phase-b-empty"><strong>沒有符合的詞</strong><p>試試其他關鍵字。</p></div>;
    if (filter === "auto") return <div className="phase-b-empty"><strong>還沒有自動學到的詞</strong><p>{learning?.enabled ? "你在聽寫後改過的短詞，會出現在這裡。" : <>從修正學習尚未開啟。<button className="text-button" onClick={onOpenLearning}>前往設定</button></>}</p></div>;
    if (filter === "manual" && items.length) return <div className="phase-b-empty"><strong>還沒有手動加入的詞</strong><p>加入常說的人名或工具，讓下次聽寫更順手。</p></div>;
    return <div className="phase-b-empty dictionary-empty"><strong>字典還沒有詞</strong><p>加入常說的人名或工具，讓下次聽寫更順手。</p>
      <div className="dictionary-empty-actions"><button ref={addButton} className="btn-primary" disabled={busy} onClick={(event) => openWordDialog(null, event.currentTarget)}>新增詞…</button><button className="text-button" disabled={busy || reading} onClick={(event) => pickFile(event.currentTarget)}>從檔案匯入…</button></div>
    </div>;
  };
  return <div className="page-in dictionary-page">
    <header className="phase-b-heading"><h1>字典</h1>{!empty && <div className="phase-b-header-actions">
      <button className="btn" disabled={!ready || busy || reading} title="CSV 或純文字檔，每行一個詞；要自動改正就寫「常被聽成,應該是」" onClick={(event) => pickFile(event.currentTarget)}>{reading ? "讀取中…" : "匯入…"}</button>
      <button ref={addButton} className="btn-primary" disabled={!ready || busy} onClick={(event) => openWordDialog(null, event.currentTarget)}>新增詞…</button>
    </div>}</header>
    <input ref={fileInput} type="file" hidden aria-label="匯入字典檔案" accept=".csv,.txt,text/csv,text/plain" onChange={(event) => { const file = event.target.files?.[0]; event.target.value = ""; void readFile(file); }} />
    {selecting ? <div className="dictionary-selection-toolbar" role="group" aria-label="字典選擇">
      <button className="phase-b-icon" disabled={busy} aria-label={allSelected ? "取消全選" : "全選"} title={allSelected ? "取消全選" : "全選"} aria-pressed={allSelected} aria-checked={allSelected ? true : "mixed"} onClick={() => setSelectedIds(allSelected ? new Set() : new Set(filtered.map((item) => item.id)))}><SelectionIcon checked={allSelected} mixed={!allSelected} /></button>
      <span>已選擇 {selected.length} 個詞</span>
      <div className="dictionary-selection-actions"><button className="btn" disabled={busy} onClick={cancelSelection}>取消</button><button className="btn danger-quiet" disabled={busy} onClick={(event) => confirmRemove(selected, event.currentTarget)}>移除…</button></div>
    </div> : <div className="phase-b-toolbar">
      <div className="phase-b-segments" role="group" aria-label="字典來源">{[["all", "所有"], ["auto", "自動新增"], ["manual", "手動新增"]].map(([id, label]) => <button key={id} aria-pressed={filter === id} onClick={() => setFilter(id)}>{id === "auto" && <span className="learned-icon" aria-hidden="true">✦</span>}{label}</button>)}</div>
      <button ref={searchToggle} className="phase-b-icon" aria-label="搜尋字典" title="搜尋（⌘F）" aria-expanded={searchOpen} onClick={() => { setSearchOpen(!searchOpen); setQuery(""); }}><SearchIcon /></button>
    </div>}
    {searchOpen && !selecting && <SearchField label="搜尋詞" placeholder="搜尋詞…" value={query} onChange={setQuery} focusSignal={searchFocus} onClose={() => { setSearchOpen(false); searchToggle.current?.focus(); }} />}
    {error && !dialog && !importing && <p className="config-error" role="alert">{error}{errorKind === "load" && <button className="btn" disabled={busy} onClick={() => void reload()}>重試</button>}</p>}
    {!ready && !error && <p role="status">正在讀取字典…</p>}
    {reading && <p className="helper-text" role="status">正在讀取檔案…</p>}
    {ready && filtered.length > 0 && <div className={`dictionary-grid ${selecting ? "selecting" : ""}`}>{filtered.map((item) => <DictionaryWord key={item.id} item={item} selecting={selecting} selected={selectedIds.has(item.id)} busy={busy} menuOpen={menuId === item.id}
      onMenu={(open) => setMenuId(open ? item.id : null)} onToggle={() => toggleSelection(item.id)}>
      {(trigger) => menuItems(item, trigger)}
    </DictionaryWord>)}</div>}
    {ready && !error && filtered.length === 0 && emptyState()}
    {message && <p className="save-feedback" role="status">{message}</p>}
    {dialog && <WordDialog entry={dialog.entry} opener={dialog.opener} busy={busy} error={error} onClose={() => { setDialog(null); setError(""); }} onSave={save} />}
    {importing && <ImportDialog preview={importing.preview} opener={importing.opener} busy={busy} error={error} terms={terms} rules={rules} onClose={() => { setImporting(null); setError(""); }} onImport={importItems} />}
    {deleteConfirmation && <RemoveWordsDialog items={deleteConfirmation.items} opener={deleteConfirmation.opener} fallbackFocus={deleteConfirmation.fallbackFocus} busy={busy} onClose={() => setDeleteConfirmation(null)} onConfirm={() => void removeConfirmed()} />}
  </div>;
}
