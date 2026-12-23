import { microphoneBlocked, speechReady, type Status } from "./types";
import { cloudSttNameByHost } from "./components/sttProviders";

/** 「失敗時可能改用 A、B、本機」：列出可能收到音訊的服務。連線失敗會直接退本機、暫停中的會略過，所以不承諾順序。
 *  雲端全在暫停而暫時走本機時，改說哪些服務恢復後可能收到音訊。 */
export function speechFallbackText(status: Status): string | null {
  const fallbacks = status.stt_fallbacks ?? [];
  if (fallbacks.length) return `失敗時可能改用 ${fallbacks.join("、")}`;
  const paused = pausedCloudServices(status);
  return paused.length ? `暫停中，恢復後可能使用 ${paused.join("、")}` : null;
}

/** 路線暫時改走本機、但暫停結束後仍可能收到音訊的雲端服務（已啟用、已同意、有金鑰）。 */
export function pausedCloudServices(status: Status): string[] {
  return speechRouteIsLocal(status) ? status.stt_cloud_allowed ?? [] : [];
}

function speechRouteIsLocal(status: Status): boolean {
  return !status.stt_provider || status.stt_provider === "local" || status.stt_effective_route === "local";
}

/** 首次設定「試說一句」：開口前說清楚這段練習的聲音和文字會送到哪裡。 */
export function practiceRouteNote(status: Status): string {
  const primary = (status.stt_label ?? "").split(" · ")[0];
  const fallbacks = status.stt_fallbacks ?? [];
  const paused = pausedCloudServices(status);
  // 雲端只是暫停時不能說「不會送出」：暫停可能在錄音途中結束，錄完重新選路線後就會送到雲端。
  const speech = !speechRouteIsLocal(status)
    ? `這段練習的聲音會送到 ${primary} 辨識${fallbacks.length ? `，失敗時可能改用 ${fallbacks.join("、")}` : ""}`
    : paused.length
      ? `這段練習目前在這台 Mac 上辨識；${paused.join("、")} 恢復後可能改送到那裡`
      : "這段練習的聲音只在這台 Mac 上辨識，不會送出";
  const polishing = status.effective_mode && status.effective_mode !== "raw" && status.execution_location && status.execution_location !== "none";
  if (!polishing) return `${speech}。`;
  if (status.execution_location !== "cloud") return `${speech}；AI 整理也在這台 Mac 上處理。`;
  const host = (() => {
    try { return status.endpoint_origin ? new URL(status.endpoint_origin).hostname : ""; } catch { return ""; }
  })();
  // Codex 走本機已登入的 CLI，沒有 endpoint_origin；後端知道是 OpenAI Codex。
  const polisher = status.llm_provider === "codex" ? "OpenAI Codex" : (host && cloudSttNameByHost(host)) || host || "AI 整理服務";
  // Codex 校字只有在本次有可用的校字候選詞時才會啟動（polish.rs：沒有候選詞就不送、codex_payload_started=false）。
  if (status.llm_provider === "codex") return `${speech}；有可用的校字候選詞時，辨識出的文字才可能送到 ${polisher}。`;
  return `${speech}；辨識出的文字會再送到 ${polisher} 整理。`;
}

/** 輸入裝置的實際狀態：指定的裝置沒接上時，錄音會退回系統預設；系統預設也沒有時就沒有麥克風可用。 */
export function inputDeviceState(status: Status): { missing: string | null; unavailable: boolean; note: string } {
  const pinned = status.input_device;
  const devices = status.input_devices ?? [];
  if (pinned && devices.includes(pinned)) return { missing: null, unavailable: false, note: "已指定，不隨系統預設切換。" };
  // 錄音找不到指定裝置時改用系統預設（audio.rs pick_device）；連系統預設都沒有就錄不到音。
  const unavailable = !status.default_input || devices.length === 0;
  if (!pinned) return {
    missing: null, unavailable,
    note: unavailable ? "沒有偵測到可用的麥克風，請接上或在系統設定選擇輸入裝置。" : `跟隨系統預設，目前是 ${status.default_input}。`,
  };
  return {
    missing: pinned, unavailable,
    note: unavailable ? `指定的 ${pinned} 沒有連接，也沒有其他可用的麥克風。` : `指定的 ${pinned} 沒有連接，目前改用系統預設（${status.default_input}）。`,
  };
}

/** 「現在能不能聽寫」：首頁與側欄共用同一套判斷（含顏色），另外說出卡在哪一步。 */
export function dictationReadiness(status: Status): { ready: boolean; busy: boolean; color: string; title: string; detail: string } {
  if (status.dictation_state === "recording") return { ready: true, busy: true, color: "var(--red)", title: "錄音中", detail: "" };
  if (status.dictation_state === "processing") return { ready: true, busy: true, color: "var(--accent)", title: "處理中", detail: "" };
  const blocker = !status.setup_completed ? "還沒完成首次設定。"
    : microphoneBlocked(status) ? "需要麥克風權限。"
    : inputDeviceState(status).unavailable ? "沒有可用的麥克風。"
    : !status.accessibility ? "需要輔助使用權限，快捷鍵才會生效。"
    : !status.hotkey_active ? "已授權，快捷鍵未開啟。"
    : !speechReady(status) ? "辨識服務還沒準備好。"
    : "";
  return blocker
    ? { ready: false, busy: false, color: "var(--amber)", title: "尚未就緒", detail: blocker }
    : { ready: true, busy: false, color: "var(--green)", title: "可以開始聽寫", detail: "" };
}
