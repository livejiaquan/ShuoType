//! 失敗回饋的「結果→載體」規則表（SPEC D19）。
//!
//! 純函式、無副作用：pipeline 在 outcome 分流處查表決定送什麼到膠囊、
//! lib.rs 查表決定要不要開復原視窗、歷史列標籤由這裡產生 key 再交給前端畫。
//! 分級依「使用者接下來要做什麼」：
//! - A 立刻行動：文字或音訊已保留但沒進目標 App，或不處理的話下一次聽寫也會失敗。
//! - B 事後處理：已交付或已退回，但結果與預期不同。
//! - C 純資訊：沒有結果也沒有東西要救，重講即可。

use crate::inject::PasteOutcome;
use crate::polish::PolishFallbackReason;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Attention {
    /// A：開復原視窗＋膠囊錯誤態帶文字。
    Act,
    /// B：膠囊帶文字（已貼上用提示態、未貼上用錯誤態）＋歷史列標籤。
    Later,
    /// C：膠囊圖示或短文字，不開視窗。
    Info,
}

/// 依聽寫／語音任務的終態分級。未知的 outcome 一律視為 A（保守：寧可多開一次視窗）。
pub fn attention(outcome: &str) -> Attention {
    match outcome {
        "paste_failed" | "focus_changed" | "mic_unavailable" | "stt_failed" | "error" => {
            Attention::Act
        }
        "translate_failed" | "rewrite_failed" => Attention::Later,
        "pasted" | "cancelled" | "too_short" | "silent" | "empty_transcript" => Attention::Info,
        _ => Attention::Act,
    }
}

/// 復原視窗只給 A 級；`pasted`／`cancelled` 永遠不開。
/// 沒貼上、辨識失敗、麥克風、其他錯誤都改由膠囊卡片處理（複製／重試／打開設定），不開：
/// 使用者的視線在游標附近，就地處理比另開視窗少打斷一次。
pub fn needs_recovery_window(outcome: &str) -> bool {
    attention(outcome) == Attention::Act
        && !matches!(
            outcome,
            "paste_failed" | "focus_changed" | "stt_failed" | "mic_unavailable" | "error"
        )
}

/// 未貼上的終態在膠囊顯示的一行文字；`pasted`／`cancelled` 由事件當下的圖示負責，回 None。
pub fn failure_cue(outcome: &str) -> Option<&'static str> {
    Some(match outcome {
        "paste_failed" => "無法貼上，文字已保留",
        "focus_changed" => "找不到輸入位置，文字已保留",
        "mic_unavailable" => "麥克風不可用",
        "stt_failed" => "辨識失敗",
        "translate_failed" => "翻譯失敗，原文已保留",
        "rewrite_failed" => "改寫失敗，選取文字未變動",
        "too_short" => "錄音太短",
        "silent" => "沒有收到聲音",
        "empty_transcript" => "沒有辨識出文字",
        "pasted" | "cancelled" => return None,
        _ => "聽寫未完成",
    })
}

/// 整理退回原文是否算「執行失敗」。同意未確認、僅限本機、provider 未設定是設定狀態：
/// 每次聽寫都會發生，提示只會變成噪音；只留歷史細節。
pub fn polish_fallback_is_failure(reason: PolishFallbackReason) -> bool {
    use PolishFallbackReason as R;
    !matches!(
        reason,
        R::NaturalConsentRequired
            | R::IntentConsentRequired
            | R::CorrectConsentRequired
            | R::OrganizeConsentRequired
            | R::ProviderUnavailable
            | R::LocalOnly
            | R::CloudConsentRequired
            | R::CodexAuthRequired
            | R::InvalidCustomUrl
    )
}

/// 整理執行失敗、已貼上原文時的膠囊文字。
pub fn polish_fallback_notice(reason: Option<PolishFallbackReason>) -> Option<&'static str> {
    reason
        .filter(|reason| polish_fallback_is_failure(*reason))
        .map(|_| "整理未完成，已貼上原文")
}

/// 貼上後的膠囊提示：換手、剪貼簿未還原、整理退回原文依序以「；」併成一行。
/// 剪貼簿沒還原時一定要讓使用者知道——下一次 Cmd+V 會貼出這次的聽寫文字，
/// 而不是他原本複製的內容。
pub fn post_paste_notice(
    failover: Option<String>,
    clipboard: PasteOutcome,
    polish: Option<&'static str>,
) -> Option<String> {
    let mut parts: Vec<String> = Vec::new();
    if let Some(failover) = failover {
        parts.push(failover);
    }
    match (clipboard, parts.is_empty()) {
        (PasteOutcome::Clean, _) => {}
        (PasteOutcome::ClipboardNotRestored, true) => parts.push("已貼上；剪貼簿未能還原".into()),
        (PasteOutcome::ClipboardNotRestored, false) => parts.push("剪貼簿未能還原".into()),
    }
    if let Some(polish) = polish {
        parts.push(polish.into());
    }
    (!parts.is_empty()).then(|| parts.join("；"))
}

/// 歷史列額外標籤的 key（前端只負責把 key 畫成 pill，文案在前端）。
pub fn history_notices(
    stt_switched: bool,
    clipboard: PasteOutcome,
    polish: Option<PolishFallbackReason>,
) -> Vec<&'static str> {
    let mut notices = Vec::new();
    if stt_switched {
        notices.push("stt_switched");
    }
    if clipboard == PasteOutcome::ClipboardNotRestored {
        notices.push("clipboard_not_restored");
    }
    if polish.is_some_and(polish_fallback_is_failure) {
        notices.push("polish_fallback");
    }
    notices
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL_OUTCOMES: [&str; 12] = [
        "pasted",
        "cancelled",
        "paste_failed",
        "focus_changed",
        "mic_unavailable",
        "stt_failed",
        "error",
        "translate_failed",
        "rewrite_failed",
        "too_short",
        "silent",
        "empty_transcript",
    ];

    #[test]
    fn recovery_window_only_for_act_level() {
        // 沒貼上、辨識失敗、麥克風、其他錯誤都改由膠囊卡片處理，不開復原視窗。
        for outcome in [
            "paste_failed",
            "focus_changed",
            "mic_unavailable",
            "stt_failed",
            "error",
        ] {
            assert!(!needs_recovery_window(outcome), "{outcome}");
        }
        // 只剩規則表沒列到的新終態，保守開視窗。
        assert!(needs_recovery_window("something_new"));
        for outcome in [
            "pasted",
            "cancelled",
            "too_short",
            "silent",
            "empty_transcript",
            "translate_failed",
            "rewrite_failed",
        ] {
            assert!(!needs_recovery_window(outcome), "{outcome}");
        }
        // 未知終態保守處理。
        assert_eq!(attention("something_new"), Attention::Act);
    }

    #[test]
    fn every_non_pasted_outcome_has_one_line_capsule_text() {
        for outcome in ALL_OUTCOMES {
            let cue = failure_cue(outcome);
            if matches!(outcome, "pasted" | "cancelled") {
                assert_eq!(cue, None, "{outcome}");
            } else {
                let text = cue.unwrap_or_else(|| panic!("{outcome} 缺膠囊文字"));
                assert!(!text.contains('\n'));
                assert!(text.chars().count() <= 16, "{outcome}: {text}");
            }
        }
        assert_eq!(failure_cue("unexpected"), Some("聽寫未完成"));
    }

    #[test]
    fn config_gated_polish_fallbacks_are_not_failures() {
        use PolishFallbackReason as R;
        for reason in [
            R::NaturalConsentRequired,
            R::IntentConsentRequired,
            R::LocalOnly,
            R::ProviderUnavailable,
            R::CloudConsentRequired,
            R::CodexAuthRequired,
        ] {
            assert_eq!(polish_fallback_notice(Some(reason)), None, "{reason:?}");
            assert!(history_notices(false, PasteOutcome::Clean, Some(reason)).is_empty());
        }
        for reason in [
            R::ProviderError,
            R::EmptyOutput,
            R::MeaningAnchorMismatch,
            R::CodexTimeout,
            R::LengthViolation,
        ] {
            assert_eq!(
                polish_fallback_notice(Some(reason)),
                Some("整理未完成，已貼上原文"),
                "{reason:?}"
            );
            assert_eq!(
                history_notices(false, PasteOutcome::Clean, Some(reason)),
                vec!["polish_fallback"]
            );
        }
        assert_eq!(polish_fallback_notice(None), None);
    }

    #[test]
    fn post_paste_notice_joins_in_fixed_order() {
        assert_eq!(post_paste_notice(None, PasteOutcome::Clean, None), None);
        assert_eq!(
            post_paste_notice(Some("換手".into()), PasteOutcome::Clean, None).as_deref(),
            Some("換手")
        );
        assert_eq!(
            post_paste_notice(None, PasteOutcome::ClipboardNotRestored, None).as_deref(),
            Some("已貼上；剪貼簿未能還原")
        );
        assert_eq!(
            post_paste_notice(
                Some("換手".into()),
                PasteOutcome::ClipboardNotRestored,
                None
            )
            .as_deref(),
            Some("換手；剪貼簿未能還原")
        );
        assert_eq!(
            post_paste_notice(
                Some("換手".into()),
                PasteOutcome::ClipboardNotRestored,
                Some("整理未完成，已貼上原文")
            )
            .as_deref(),
            Some("換手；剪貼簿未能還原；整理未完成，已貼上原文")
        );
        assert_eq!(
            post_paste_notice(None, PasteOutcome::Clean, Some("整理未完成，已貼上原文")).as_deref(),
            Some("整理未完成，已貼上原文")
        );
    }

    #[test]
    fn history_notice_keys_follow_the_table() {
        assert_eq!(
            history_notices(
                true,
                PasteOutcome::ClipboardNotRestored,
                Some(PolishFallbackReason::ProviderError)
            ),
            vec!["stt_switched", "clipboard_not_restored", "polish_fallback"]
        );
        assert!(history_notices(false, PasteOutcome::Clean, None).is_empty());
    }
}
