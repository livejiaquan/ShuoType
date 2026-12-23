//! 查詢目前程序的 TCC 授權，不把「stream 已建立」當作有權收音。
//! macOS 拒絕權限時可能仍提供全零 samples。

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MicrophonePermission {
    NotDetermined,
    Restricted,
    Denied,
    Authorized,
    Unknown,
}

impl MicrophonePermission {
    pub fn ensure_authorized(self) -> Result<(), String> {
        match self {
            Self::Authorized => Ok(()),
            Self::NotDetermined => Err("尚未允許麥克風。請在首次設定按「允許麥克風」，完成授權後再測試。".into()),
            Self::Denied => Err("macOS 尚未允許目前這個 ShuoType 收音。請打開系統設定的麥克風權限；若已勾選，請重新打開 ShuoType 後再試。".into()),
            Self::Restricted => Err("麥克風受系統或管理員限制，請檢查螢幕使用時間或裝置管理政策。".into()),
            Self::Unknown => Err("無法確認麥克風權限，請重新打開 ShuoType 後再試。".into()),
        }
    }
}

pub fn status() -> MicrophonePermission {
    #[cfg(target_os = "macos")]
    {
        // AVAuthorizationStatus 是 NSInteger；此 API 只讀權限，不開啟裝置。
        let value: isize = unsafe {
            objc2::msg_send![objc2::class!(AVCaptureDevice), authorizationStatusForMediaType: AVMediaTypeAudio]
        };
        match value {
            0 => MicrophonePermission::NotDetermined,
            1 => MicrophonePermission::Restricted,
            2 => MicrophonePermission::Denied,
            3 => MicrophonePermission::Authorized,
            _ => MicrophonePermission::Unknown,
        }
    }
    #[cfg(not(target_os = "macos"))]
    MicrophonePermission::Authorized
}

/// 只由使用者點擊觸發。系統持有 completion block；不等待對話框、不鎖錄音閘門。
pub fn request() -> Result<(), String> {
    match status() {
        MicrophonePermission::Authorized => Ok(()),
        MicrophonePermission::NotDetermined => {
            #[cfg(target_os = "macos")]
            unsafe {
                let completion = block2::RcBlock::new(|_: objc2::runtime::Bool| {});
                let _: () = objc2::msg_send![objc2::class!(AVCaptureDevice),
                    requestAccessForMediaType: AVMediaTypeAudio,
                    completionHandler: &*completion];
            }
            Ok(())
        }
        other => other.ensure_authorized(),
    }
}

#[cfg(target_os = "macos")]
#[link(name = "AVFoundation", kind = "framework")]
extern "C" {
    static AVMediaTypeAudio: &'static objc2_foundation::NSString;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn denied_or_pending_permission_never_opens_a_silent_capture() {
        for state in [
            MicrophonePermission::NotDetermined,
            MicrophonePermission::Denied,
            MicrophonePermission::Restricted,
            MicrophonePermission::Unknown,
        ] {
            assert!(state.ensure_authorized().is_err());
        }
        assert!(MicrophonePermission::Authorized.ensure_authorized().is_ok());
    }
}
