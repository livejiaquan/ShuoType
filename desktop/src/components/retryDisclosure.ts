import { CLOUD_STT } from "./sttProviders";

/** 與後端 ProviderId 的固定端點一致；未知服務不得被推定為本機。 */
export function retryDisclosure(provider: string | undefined) {
  if (provider === "local") return { name: "本機模型", text: "使用目前本機語音模型重新辨識，不產生 API 費用。", allowed: true };
  const service = provider ? CLOUD_STT[provider] ?? null : null;
  return service ? { name: service.name, text: `將這段音訊再次送到 ${service.name}（${service.host}），可能再次計費。先前已送出的請求無法撤回。`, allowed: true }
    : { name: "尚未確認的服務", text: "無法確認重試目的地，請重新載入辨識服務設定後再試。", allowed: false };
}
