import { microphoneBlocked, type Status } from "../types";

export default function MicrophonePermission({ status, call }: {
  status: Status;
  call: (command: string) => void;
}) {
  if (!microphoneBlocked(status)) return null;
  const pending = status.microphone_permission === "not_determined";
  const restricted = status.microphone_permission === "restricted";
  return <div className="config-error" role="status">
    <p>{pending ? "先允許 ShuoType 使用麥克風，再開始收音測試。" : restricted
      ? "麥克風受系統或管理員限制，請檢查螢幕使用時間或裝置管理政策。"
      : "macOS 尚未允許目前這個 ShuoType 收音。若系統設定已勾選，請重新打開 ShuoType 後再試。"}</p>
    <button className="btn" onClick={() => call(pending ? "request_microphone_permission" : "open_microphone_settings")}>{pending ? "允許麥克風" : "打開麥克風權限設定"}</button>
  </div>;
}
