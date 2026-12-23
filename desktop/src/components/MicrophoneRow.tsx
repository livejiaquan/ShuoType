import { useEffect, useRef, useState } from "react";
import type { MicLevel, Status } from "../types";
import { Row } from "../ui";
import { microphoneSummary } from "../microphones";
import MicrophonePicker from "./MicrophonePicker";

/**
 * 設定 → 一般「麥克風」：右側寫現在用哪一支，按「更改…」開選擇視窗。
 * 只有「排第一的裝置沒接上」用警示色。
 */
export default function MicrophoneRow({ status, mic, onChanged, focusRequested, onFocusHandled }: {
  status: Status;
  mic: MicLevel;
  onChanged: () => void;
  /** 從膠囊卡片「換麥克風」過來：直接打開選擇視窗。 */
  focusRequested?: boolean;
  onFocusHandled?: () => void;
}) {
  const [open, setOpen] = useState(false);
  const buttonRef = useRef<HTMLButtonElement>(null);
  const summary = microphoneSummary(status.microphones);
  const current = summary.warn ? status.microphones?.current_device ?? "系統預設" : summary.text;

  useEffect(() => {
    if (!focusRequested) return;
    buttonRef.current?.scrollIntoView?.({ block: "center" });
    buttonRef.current?.focus();
    setOpen(true);
    onFocusHandled?.();
  }, [focusRequested, onFocusHandled]);

  return <>
    {/* 目前值放右側（像系統設定）；只有排第一的裝置沒接上時，才在說明位置用警示色寫原因。 */}
    <Row label="麥克風" sub={summary.warn ? <span className="mic-summary warn">{summary.text}</span> : undefined}>
      <div className="mic-row-value">
        {current && <span className="mic-row-current" title={current}>{current}</span>}
        <button ref={buttonRef} className="btn no-drag" aria-haspopup="dialog" onClick={() => setOpen(true)}>更改…</button>
      </div>
    </Row>
    {open && <MicrophonePicker status={status} mic={mic} onChanged={onChanged} onClose={() => setOpen(false)} />}
  </>;
}
