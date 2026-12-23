fn main() {
    // build.rs 的 compile-time cfg 是「build host」，不是 Cargo 正在編的
    // target。交叉編譯／universal 必須讀 Cargo 注入的 target env，
    // 否則 Intel host 編 arm64 會漏連 bridge，arm64 host 編 x86_64 則會錯連 arm64 object。
    println!("cargo:rerun-if-env-changed=CARGO_CFG_TARGET_OS");
    println!("cargo:rerun-if-env-changed=CARGO_CFG_TARGET_ARCH");
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_arch = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    if target_os == "macos" && target_arch == "aarch64" {
        build_apple_intelligence_bridge();
    }

    // Keep this list in sync with lib.rs generate_handler: only listed commands
    // receive per-window permissions in capabilities/*.json.
    const APP_COMMANDS: &[&str] = &[
        "get_audio_recovery",
        "discard_audio_recovery",
        "retry_audio_recovery",
        "get_stt_services",
        "refresh_stt_quota",
        "update_stt_services",
        "ack_stt_failover",
        "set_stt_service_key",
        "set_stt_service_consent",
        "set_stt_service_option",
        "set_stt_service_model",
        "check_stt_service",
        "open_stt_key_page",
        "open_stt_guide_source",
        "get_vocabulary",
        "get_edit_learning",
        "set_edit_learning",
        "manage_learned_term",
        "set_vocabulary",
        "get_status",
        "get_hardware_profile",
        "get_report_info",
        "check_for_update",
        "set_update_check_enabled",
        "skip_update_version",
        "install_update",
        "open_release_page",
        "open_project_page",
        "open_issue_page",
        "set_input_device",
        "set_microphone_ranking",
        "mic_test_start",
        "request_microphone_permission",
        "mic_test_stop",
        "list_models",
        "download_model",
        "cancel_download",
        "set_model",
        "delete_model",
        "get_llm_config",
        "set_llm_config",
        "set_polish_mode",
        "set_rewrite_consent",
        "set_target_language",
        "set_intent_cursor_context",
        "set_local_only",
        "get_codex_status",
        "enable_codex_provider",
        "set_codex_correction_preferences",
        "set_codex_context_terms_enabled",
        "test_codex_polish",
        "cancel_codex_test",
        "set_llm_key",
        "list_provider_models",
        "test_polish",
        "get_dictionary",
        "add_dictionary_entry",
        "get_recovery_notice",
        "dismiss_recovery",
        "open_recovery_settings",
        "set_dictionary",
        "set_context_enabled",
        "get_context_audit",
        "clear_context_audit",
        "complete_setup",
        "list_builtin_llms",
        "download_builtin_llm",
        "delete_builtin_llm",
        "set_action_hotkey",
        "open_accessibility_settings",
        "open_dictation_practice",
        "open_microphone_settings",
        "open_keyboard_settings",
        "set_practice_target",
        "reset_accessibility",
        "get_permission_diagnostics",
        "reveal_current_app",
        "get_history",
        "get_recordings",
        "delete_recording",
        "retry_recording",
        "cancel_recording_retry",
        "get_usage_stats",
        "get_pending_result",
        "clear_pending_result",
        "clear_history",
        "delete_history_entry",
        "history_entry_deletes_recording",
        "set_history_enabled",
        "set_recording_feedback",
        "set_autostart",
        "set_typing_hint_enabled",
        "set_typing_speed_cpm",
        "set_history_retention",
        "count_history_to_prune",
        "copy_text",
        "retry_hotkey",
    ];
    tauri_build::try_build(
        tauri_build::Attributes::new()
            .app_manifest(tauri_build::AppManifest::new().commands(APP_COMMANDS)),
    )
    .expect("tauri build failed");
}

/// 把 swift/apple_intelligence.swift 編成靜態庫連進 binary（Handy 實證模式）。
/// SDK 沒有 FoundationModels 時改編 stub，並靠 -weak_framework 讓 app 在
/// 沒有該 framework 的舊 macOS 也能啟動（runtime 由 @available 把關）。
fn build_apple_intelligence_bridge() {
    use std::env;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    const REAL_SWIFT_FILE: &str = "swift/apple_intelligence.swift";
    const STUB_SWIFT_FILE: &str = "swift/apple_intelligence_stub.swift";

    println!("cargo:rerun-if-changed={REAL_SWIFT_FILE}");
    println!("cargo:rerun-if-changed={STUB_SWIFT_FILE}");

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR not set"));
    let object_path = out_dir.join("apple_intelligence.o");
    let static_lib_path = out_dir.join("libshuotype_apple_ai.a");

    // SDKROOT/SWIFTC 環境變數可覆寫，支援非 Xcode 工具鏈
    let sdk_path = env::var("SDKROOT").unwrap_or_else(|_| {
        String::from_utf8(
            Command::new("xcrun")
                .args(["--sdk", "macosx", "--show-sdk-path"])
                .output()
                .expect("Failed to locate macOS SDK")
                .stdout,
        )
        .expect("SDK path is not valid UTF-8")
        .trim()
        .to_string()
    });

    let has_foundation_models = Path::new(&sdk_path)
        .join("System/Library/Frameworks/FoundationModels.framework")
        .exists();
    let source_file = if has_foundation_models {
        REAL_SWIFT_FILE
    } else {
        println!(
            "cargo:warning=FoundationModels SDK not found — building Apple Intelligence stub."
        );
        STUB_SWIFT_FILE
    };

    let swiftc_path = env::var("SWIFTC").unwrap_or_else(|_| {
        String::from_utf8(
            Command::new("xcrun")
                .args(["--find", "swiftc"])
                .output()
                .expect("Failed to locate swiftc")
                .stdout,
        )
        .expect("swiftc path is not valid UTF-8")
        .trim()
        .to_string()
    });

    // -parse-as-library：避免 script mode 產生 _main 符號蓋掉 Rust 的 main
    let status = Command::new(&swiftc_path)
        .args([
            "-parse-as-library",
            "-module-cache-path",
            out_dir
                .join("swift-module-cache")
                .to_str()
                .expect("cache path utf8"),
            "-target",
            "arm64-apple-macosx11.0",
            "-sdk",
            &sdk_path,
            "-O",
            "-c",
            source_file,
            "-o",
            object_path.to_str().expect("object path utf8"),
        ])
        .status()
        .expect("Failed to invoke swiftc");
    assert!(status.success(), "swiftc failed to compile {source_file}");

    // 走 xcrun 定位 Apple libtool——PATH 上可能有同名的 GNU libtool（conda/brew）
    let status = Command::new("xcrun")
        .args([
            "libtool",
            "-static",
            "-o",
            static_lib_path.to_str().expect("lib path utf8"),
            object_path.to_str().expect("object path utf8"),
        ])
        .status()
        .expect("Failed to run libtool");
    assert!(status.success(), "libtool failed");

    let toolchain_swift_lib = Path::new(&swiftc_path)
        .parent()
        .and_then(|p| p.parent())
        .map(|root| root.join("lib/swift/macosx"))
        .expect("Unable to determine Swift toolchain lib directory");
    let sdk_swift_lib = Path::new(&sdk_path).join("usr/lib/swift");

    println!("cargo:rustc-link-search=native={}", out_dir.display());
    println!("cargo:rustc-link-lib=static=shuotype_apple_ai");
    println!(
        "cargo:rustc-link-search=native={}",
        toolchain_swift_lib.display()
    );
    println!("cargo:rustc-link-search=native={}", sdk_swift_lib.display());
    println!("cargo:rustc-link-lib=framework=Foundation");
    if has_foundation_models {
        println!("cargo:rustc-link-arg=-weak_framework");
        println!("cargo:rustc-link-arg=FoundationModels");
    }
    println!("cargo:rustc-link-arg=-Wl,-rpath,/usr/lib/swift");
}
