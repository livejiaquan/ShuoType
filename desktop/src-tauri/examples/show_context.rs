//! 測試工具：印出目前前景視窗的 AX 上下文與抽出的詞彙偏置（無聲驗證）。
//! 與聽寫走同一條路：先取焦點指紋，再只讀同一個視窗／欄位的內容。
//! 用法：cargo run --example show_context（跑在有輔助使用權限的終端機）
use shuotype_lib::context;

fn main() {
    let snapshot = context::begin_paste_target_capture()
        .and_then(context::finish_paste_target_capture)
        .and_then(|target| context::capture_snapshot_for_target(&target));
    match snapshot {
        Some(snapshot) => {
            let ctx = snapshot.text;
            println!("── 擷取到的上下文（{} 字） ──", ctx.chars().count());
            println!("{ctx}");
            let dict = vec!["PyTorch".to_string()];
            let terms = context::context_terms(&dict, &ctx, 15);
            println!("── 詞彙偏置（{}） ──", terms.len());
            println!("{}", terms.join("、"));
            println!("── initial_prompt ──");
            println!(
                "{}",
                shuotype_lib::stt::build_initial_prompt(&terms).unwrap_or_default()
            );
        }
        None => println!("擷取不到上下文（沒有輔助使用權限？）"),
    }
}
