import type { ReactNode } from "react";
import type { Status } from "../types";
import SttServices from "./SttServices";

/** 首次設定與舊入口也使用同一份服務順序、就緒狀態與設定交易。 */
export default function SpeechSettings({ status, refresh, localDetail }: {
  status: Status; refresh: () => void; localDetail?: ReactNode;
}) {
  return <SttServices
    localSub={`${status.model_label ?? "Whisper"} · 在這台 Mac 上處理`}
    localReady={status.model_present}
    locked={status.dictation_state !== "idle"}
    onChanged={refresh}
    localDetail={localDetail}
  />;
}
