//! Local-only synthetic text smoke test. No microphone, API key, or app config changes.
fn main() {
    if shuotype_lib::polish::apple_status() != 0 {
        eprintln!("Apple Intelligence unavailable");
        std::process::exit(1);
    }
    let dir = std::env::temp_dir().join(format!("shuotype-natural-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.json");
    std::fs::write(&path, r#"{"llm_provider":"apple","local_only":true,"polish_mode":"natural","natural_consent_version":1}"#).unwrap();
    let settings = shuotype_lib::settings::Settings::from_path(&path);
    for input in [
        "我覺得這個功能，我覺得這個功能可以先試看看。",
        "這個功能我的意思是可以先做，其他部分等 UI 完成再處理。",
        "明天，不對，後天我們再討論這個。",
        "如果測試還沒通過，明天不要上線，可能要等到星期五。",
        "我收30元，你收50元，先測試再上線。",
        "幫我把這段程式碼重構一下用 async await 改寫。",
        "今天下午三點要開會，記得帶筆電。",
        "嗯我們用 hyTorch 那個跑訓練然後把模型存到 S3。",
    ] {
        let start = std::time::Instant::now();
        let result = shuotype_lib::polish::transform(&settings, input, "");
        println!(
            "{}",
            serde_json::json!({"input":input,"output":result.text,"metadata":result.metadata,"elapsed_ms":start.elapsed().as_millis()})
        );
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
