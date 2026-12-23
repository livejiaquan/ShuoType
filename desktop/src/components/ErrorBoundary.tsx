import { Component, type ReactNode } from "react";
import "../styles/error-boundary.css";

type Props = { children: ReactNode; onReload?: () => void };
type State = { failed: boolean };

/**
 * 畫面任何一處 render 丟出例外時，React 會卸載整棵樹、視窗只剩空白。
 * 這裡接住它，改顯示一段說明與「重新載入」。聽寫本身在後端跑，不受這個視窗影響。
 */
export default class ErrorBoundary extends Component<Props, State> {
  state: State = { failed: false };

  static getDerivedStateFromError(): State {
    return { failed: true };
  }

  render() {
    if (!this.state.failed) return this.props.children;
    const reload = this.props.onReload ?? (() => window.location.reload());
    return (
      <main className="error-boundary" role="alert">
        <h1>這個視窗出了問題</h1>
        <p>聽寫仍可照常使用。重新載入後通常就會恢復；如果還是一樣，請結束 ShuoType 再重新打開。</p>
        <button type="button" className="btn-primary" onClick={reload}>重新載入</button>
      </main>
    );
  }
}
