//! 鎖被毒化（持有者 panic）時取回內部值繼續，避免一次 panic 連鎖讓熱鍵全失效。
//! 只用在熱鍵／dispatcher／狀態機／剪貼簿交付這類「卡住比資料略舊更糟」的路徑。
//! 取回時同時清掉 poison 旗標，讓其他地方的一般 `lock()` 不會接著連鎖 panic。
use std::sync::{Mutex, MutexGuard};

pub trait LockRecover<T> {
    fn lock_or_recover(&self) -> MutexGuard<'_, T>;
}

impl<T> LockRecover<T> for Mutex<T> {
    fn lock_or_recover(&self) -> MutexGuard<'_, T> {
        self.lock().unwrap_or_else(|poisoned| {
            tracing::warn!("recovering a poisoned lock");
            // into_inner 不會清旗標；不清的話之後別處的一般 lock().unwrap() 仍會 panic。
            self.clear_poison();
            poisoned.into_inner()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn poisoned_lock_keeps_working() {
        let lock = std::sync::Arc::new(Mutex::new(1));
        let poisoner = lock.clone();
        let _ = std::thread::spawn(move || {
            let _guard = poisoner.lock().unwrap();
            panic!("poison");
        })
        .join();
        assert!(lock.is_poisoned());
        *lock.lock_or_recover() += 1;
        assert_eq!(*lock.lock_or_recover(), 2);
        // 取回後要清掉 poison，之後別處的一般 `lock().unwrap()` 不會再 panic。
        assert!(!lock.is_poisoned());
        assert_eq!(*lock.lock().unwrap(), 2);
    }
}
