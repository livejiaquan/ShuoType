import { act } from "@testing-library/react";

/**
 * 測試專用。happy-dom 只用 WeakRef 抓住 MutationObserver 的回呼
 * （`MutationObserverListener.js`），垃圾回收後會悄悄不再通知；真的 WebKit 依規格會留住它。
 * 要驗「屬性變了、畫面跟著換」的測試改用這個：React 改完屬性後呼叫 `notify()`，結果不看運氣。
 */
export class FakeMutationObserver {
  private static live = new Set<FakeMutationObserver>();
  private static original: typeof MutationObserver | undefined;
  private static installed = false;
  private readonly callback: MutationCallback;

  constructor(callback: MutationCallback) {
    this.callback = callback;
  }

  observe() {
    FakeMutationObserver.live.add(this);
  }

  disconnect() {
    FakeMutationObserver.live.delete(this);
  }

  takeRecords(): MutationRecord[] {
    return [];
  }

  /** 在 render 之前呼叫；`reset()` 還原。只換 MutationObserver，不動其他測試 stub 的全域。 */
  static install() {
    if (!FakeMutationObserver.installed) {
      FakeMutationObserver.original = globalThis.MutationObserver;
      FakeMutationObserver.installed = true;
    }
    globalThis.MutationObserver = FakeMutationObserver as unknown as typeof MutationObserver;
  }

  static reset() {
    FakeMutationObserver.live.clear();
    if (FakeMutationObserver.installed) {
      globalThis.MutationObserver = FakeMutationObserver.original as typeof MutationObserver;
      FakeMutationObserver.installed = false;
    }
  }

  /** 通知所有正在觀察的對象（等同屬性剛被改過）。 */
  static notify() {
    act(() => {
      for (const observer of [...FakeMutationObserver.live]) {
        observer.callback([], observer as unknown as MutationObserver);
      }
    });
  }
}
