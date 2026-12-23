import type { DictationOutcome } from "./types";

export function dictationFailureCopy(outcome: DictationOutcome | null | undefined) {
  switch (outcome) {
    case "rewrite_failed": return { title: "改寫失敗，選取文字未變動", detail: "沒有改動任何文字；可以再說一次指令，或到歷史紀錄查看。" };
    case "translate_failed": return { title: "翻譯失敗，原文已保留", detail: "沒有貼上任何文字；可在歷史紀錄或此處複製原文。歷史保存關閉時，只在本次 ShuoType 執行期間保留。" };
    case "too_short": return { title: "錄音太短，還來不及聽清楚", detail: "按住快捷鍵說完再放開，或點按一下開始免持錄音。這次沒有送出辨識。" };
    case "silent": return { title: "這次沒有收到足夠的聲音", detail: "到設定測試麥克風收音，確認輸入裝置後再說一次。" };
    case "empty_transcript": return { title: "有收到錄音，但辨識沒有回傳文字", detail: "有暫存音訊時，可直接重新辨識；若反覆發生，請檢查收音與辨識服務。" };
    default: return { title: "這段聽寫沒有完成", detail: "ShuoType 遇到問題；若有保留文字，請直接複製。可回到設定檢查服務後重試。" };
  }
}
