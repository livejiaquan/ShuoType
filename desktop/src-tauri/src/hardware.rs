//! macOS 硬體分級與資源策略。
//!
//! 決策必須是純函數，讓 8/16/32 GB 與 Intel 路徑可以在 CI 模擬；
//! 實機只負責讀取實體記憶體與目前執行架構。

use serde::Serialize;

const GIB: u64 = 1024 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HardwareProfile {
    pub architecture: String,
    pub memory_gb: u64,
    pub tier: &'static str,
    pub low_memory_mode: bool,
    pub keep_models_warm: bool,
    pub recommended_stt: &'static str,
    pub recommended_llm_provider: &'static str,
    pub recommended_llm_model: &'static str,
    pub reason: String,
}

pub fn profile(apple_status: i32) -> HardwareProfile {
    let architecture = std::env::consts::ARCH.to_string();
    let memory_bytes = physical_memory_bytes();
    let memory_gb = memory_bytes.div_ceil(GIB).max(1);
    policy(memory_gb, &architecture, apple_status)
}

/// 新安裝與模型列表共用的 STT 推薦；不需要查詢 Apple Intelligence。
pub fn recommended_stt() -> &'static str {
    let architecture = std::env::consts::ARCH;
    let memory_bytes = physical_memory_bytes();
    let memory_gb = memory_bytes.div_ceil(GIB).max(1);
    stt_policy(memory_gb, architecture).1
}

/// 聽寫每次都會問：只看實體記憶體與架構（執行期間不會變），算一次就記住，
/// 不必每次都經 FFI 查 Apple Intelligence 狀態（它不影響這個判斷）。
pub fn low_memory_mode() -> bool {
    static LOW_MEMORY: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *LOW_MEMORY.get_or_init(|| {
        let memory_gb = physical_memory_bytes().div_ceil(GIB).max(1);
        low_memory_policy(memory_gb, std::env::consts::ARCH)
    })
}

fn low_memory_policy(memory_gb: u64, architecture: &str) -> bool {
    let apple_silicon = matches!(architecture, "aarch64" | "arm64");
    memory_gb <= 12 || !apple_silicon
}

pub fn policy(memory_gb: u64, architecture: &str, apple_status: i32) -> HardwareProfile {
    let apple_silicon = matches!(architecture, "aarch64" | "arm64");
    let low_memory_mode = low_memory_policy(memory_gb, architecture);
    let (tier, recommended_stt) = stt_policy(memory_gb, architecture);
    let recommended_llm_provider = if apple_silicon && apple_status == 0 {
        "apple"
    } else {
        "builtin"
    };
    let reason = if recommended_llm_provider == "apple" {
        format!("{memory_gb} GB Apple Silicon：語音模型採 {tier} 配置，文字整理交由 macOS 端上模型")
    } else if low_memory_mode {
        format!(
            "{memory_gb} GB {}：使用省記憶體語音模型，轉錄後先釋放 STT 再載入 ShuoType 內建整理模型",
            if apple_silicon {
                "Apple Silicon"
            } else {
                "Intel"
            }
        )
    } else {
        format!("{memory_gb} GB Apple Silicon：使用平衡語音模型與 ShuoType 內建整理模型")
    };

    HardwareProfile {
        architecture: architecture.to_string(),
        memory_gb,
        tier,
        low_memory_mode,
        keep_models_warm: !low_memory_mode,
        recommended_stt,
        recommended_llm_provider,
        recommended_llm_model: crate::llm::DEFAULT_MODEL_ID,
        reason,
    }
}

fn stt_policy(memory_gb: u64, architecture: &str) -> (&'static str, &'static str) {
    let apple_silicon = matches!(architecture, "aarch64" | "arm64");
    if !apple_silicon {
        ("compact", "large-v3-turbo-q5_0")
    } else if memory_gb <= 12 {
        ("compact", "large-v3-q5_0")
    } else if memory_gb >= 24 {
        ("performance", "large-v3")
    } else {
        ("balanced", "large-v3")
    }
}

#[cfg(target_os = "macos")]
fn physical_memory_bytes() -> u64 {
    use std::ffi::CString;

    let Ok(name) = CString::new("hw.memsize") else {
        return 8 * GIB;
    };
    let mut value: u64 = 0;
    let mut size = std::mem::size_of::<u64>();
    let status = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            &mut value as *mut u64 as *mut libc::c_void,
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if status == 0 && size == std::mem::size_of::<u64>() && value > 0 {
        value
    } else {
        8 * GIB
    }
}

#[cfg(not(target_os = "macos"))]
fn physical_memory_bytes() -> u64 {
    8 * GIB
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eight_gb_uses_quantized_full_whisper_and_sequential_models() {
        let p = policy(8, "aarch64", 2);
        assert_eq!(p.recommended_stt, "large-v3-q5_0");
        assert_eq!(p.recommended_llm_provider, "builtin");
        assert!(p.low_memory_mode);
        assert!(!p.keep_models_warm);
    }

    #[test]
    fn apple_intelligence_is_preferred_when_available() {
        let p = policy(16, "aarch64", 0);
        assert_eq!(p.recommended_stt, "large-v3");
        assert_eq!(p.recommended_llm_provider, "apple");
        assert!(!p.low_memory_mode);
    }

    #[test]
    fn intel_stays_on_the_compact_resource_policy() {
        let p = policy(32, "x86_64", 1);
        assert_eq!(p.recommended_stt, "large-v3-turbo-q5_0");
        assert_eq!(p.recommended_llm_provider, "builtin");
        assert!(p.low_memory_mode);
    }

    /// 快取版的判斷與完整 profile 一致，且與 Apple Intelligence 狀態無關。
    #[test]
    fn low_memory_mode_matches_profile_regardless_of_apple_status() {
        for memory_gb in [8, 12, 16, 24, 64] {
            for architecture in ["aarch64", "arm64", "x86_64"] {
                for apple_status in [0, 1, 2] {
                    assert_eq!(
                        low_memory_policy(memory_gb, architecture),
                        policy(memory_gb, architecture, apple_status).low_memory_mode
                    );
                }
            }
        }
        assert_eq!(
            low_memory_mode(),
            profile(crate::polish::apple_status()).low_memory_mode
        );
    }

    #[test]
    fn larger_apple_silicon_uses_full_large_v3_until_qwen_passes_release_gate() {
        for memory_gb in [16, 24, 32, 64] {
            assert_eq!(policy(memory_gb, "arm64", 1).recommended_stt, "large-v3");
        }
    }
}
