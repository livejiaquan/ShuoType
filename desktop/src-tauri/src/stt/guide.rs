//! 「加入雲端服務」面板的資料：各家免費額度、信用卡、資料用途、中文支援與官方來源。
//! 只寫官方頁面寫的說法，有數字就寫數字；官方沒寫的寫「官方頁面沒寫明」（面板會略過這類句子），
//! 不寫推估或論壇回報。跟著發版更新，畫面以 `VERIFIED_ON` 計算是否過期（超過 90 天提示以官方
//! 頁面為準）。查證筆記（每一格的網址與日期）：docs/research/stt-provider-guide-2026-12-03.md
//! 的「2026-12-06 重新查證」一節。

use super::provider::ProviderId;

/// 這份資料最後一次對照官方頁面的日期（YYYY-MM-DD）。
pub const VERIFIED_ON: &str = "2026-12-06";

pub struct GuideRow {
    pub label: &'static str,
    pub value: &'static str,
    /// 需要使用者留意（例如免費層資料可能拿去訓練）。
    pub warn: bool,
}

pub struct GuideSource {
    pub label: &'static str,
    /// 官方頁面；只由後端開啟，不接受前端傳入網址。
    pub url: &'static str,
}

pub struct ProviderGuide {
    pub id: ProviderId,
    /// 有免費額度可用：面板依此分成「有免費額度」「付費」兩組，不再逐列貼標籤。
    pub free: bool,
    /// 收合時的一行說明；組名已說明免費或付費，這裡只寫額度數字與條件，不重複。
    pub summary: &'static str,
    /// 同一把金鑰還能用在的其他功能（只有真的共用才寫）。
    pub shared: Option<&'static str>,
    pub rows: &'static [GuideRow],
    pub sources: &'static [GuideSource],
}

const fn row(label: &'static str, value: &'static str) -> GuideRow {
    GuideRow {
        label,
        value,
        warn: false,
    }
}

const fn warn(label: &'static str, value: &'static str) -> GuideRow {
    GuideRow {
        label,
        value,
        warn: true,
    }
}

const fn src(label: &'static str, url: &'static str) -> GuideSource {
    GuideSource { label, url }
}

/// 面板的顯示順序：有免費額度的在前（前端依 `free` 分組，順序要連續）。
pub const GUIDE: &[ProviderGuide] = &[
    ProviderGuide {
        id: ProviderId::Gemini,
        free: true,
        summary: "每天有次數上限，數字要登入 AI Studio 查看",
        // 整理／翻譯／改寫選 Gemini 時讀同一把金鑰（polish::shared_key_service）。
        shared: Some("同一把金鑰也能用在 AI 整理、翻譯、改寫"),
        rows: &[
            // 速率限制頁：上限依專案與用量等級而定、在 AI Studio 查看；RPD 在太平洋時間 0 點重置
            // （PST 是台灣 16 點、PDT 是 15 點）。
            row(
                "免費額度",
                "免費層不收費；次數上限官方沒列數字，要登入 Google AI Studio 才看得到；每天台灣下午 4 點重置（美國夏令時間是 3 點）",
            ),
            // 帳單頁：新帳號從免費層開始，升級付費層才要連結帳單帳戶。
            row("信用卡", "免費層不用綁付款方式；升級付費層才要"),
            warn(
                "資料用途",
                "免費層的內容可能拿來改進 Google 產品，也可能由人工審閱；綁定付款的專案不會",
            ),
            row("中文", "官方頁面沒寫明；ShuoType 實測中文、中英混說可用"),
        ],
        sources: &[
            src("Gemini API 定價", "https://aistudio.google.com/docs/pricing"),
            src("使用條款", "https://aistudio.google.com/docs/terms"),
            src("速率限制", "https://aistudio.google.com/docs/rate-limits"),
        ],
    },
    ProviderGuide {
        id: ProviderId::Groq,
        free: true,
        summary: "每天最多 8 小時音訊、2,000 次",
        shared: None,
        rows: &[
            // Rate Limits 頁 Free Plan 表格（頁面預設分頁）：whisper-large-v3 與 turbo 都是
            // 20 RPM、2K RPD、ASH 7.2K、ASD 28.8K。Developer 方案在另一個分頁，數字高很多。
            row(
                "免費額度",
                "Whisper 每分鐘 20 次、每天 2,000 次；音訊每小時最多 2 小時、每天最多 8 小時",
            ),
            row(
                "信用卡",
                "免費方案官方頁面沒寫明；升級 Developer 方案才要綁付款方式",
            ),
            row(
                "資料用途",
                "預設不保留內容；排除故障或調查濫用時最多保存 30 天",
            ),
            row("中文", "官方寫支援多語，沒點名中文；ShuoType 實測可用"),
        ],
        sources: &[
            src("Rate limits", "https://console.groq.com/docs/rate-limits"),
            src("資料保存", "https://console.groq.com/docs/your-data"),
        ],
    },
    ProviderGuide {
        id: ProviderId::Deepgram,
        free: true,
        summary: "註冊送 US$200，不會過期、不用信用卡",
        shared: None,
        rows: &[
            row(
                "免費額度",
                "一次性 US$200，不會過期；用完後多語模式每分鐘 US$0.0052",
            ),
            row("信用卡", "不需要"),
            row("資料用途", "預設會用於模型改進；ShuoType 每次送出都已要求不參加"),
            row("中文", "多語模式含中文（輸出簡體，ShuoType 轉成繁體）"),
        ],
        sources: &[
            src("Deepgram 定價", "https://deepgram.com/pricing"),
            src(
                "語言支援",
                "https://developers.deepgram.com/docs/models-languages-overview",
            ),
        ],
    },
    ProviderGuide {
        id: ProviderId::ElevenLabs,
        free: true,
        summary: "每月 4.5 小時，限非商業用途",
        shared: None,
        rows: &[
            // API 定價頁常見問題：Free 含 4.5 小時 Scribe 批次辨識；方案頁：Free 每月 1 萬點，
            // Starter 起才有商業授權。
            row(
                "免費額度",
                "每月 4.5 小時批次辨識；免費方案不含商業授權",
            ),
            row("信用卡", "官方頁面沒寫明，註冊時以 ElevenLabs 顯示為準"),
            row("資料用途", "可在 ElevenLabs 帳號設定關閉「資料用於訓練」"),
            row("中文", "支援中文，官方列在 90 多種語言裡"),
        ],
        sources: &[src("API 定價", "https://elevenlabs.io/pricing/api")],
    },
    ProviderGuide {
        id: ProviderId::OpenAI,
        free: false,
        summary: "每分鐘約 US$0.0045 · ShuoType 尚未實測",
        shared: None,
        rows: &[
            row("免費額度", "沒有；GPT Transcribe 每分鐘約 US$0.0045"),
            // 說明中心：新 API 帳號採預付制，加付款方式後儲值，最少 US$5。
            row("信用卡", "要；新帳號要先加付款方式並預付儲值，最少 US$5"),
            row("資料用途", "API 預設不拿去訓練，聽寫文字不保留"),
            row("中文", "官方寫支援多語與中英混說，沒列語言清單"),
        ],
        sources: &[
            src("API 定價", "https://developers.openai.com/api/docs/pricing"),
            src(
                "資料使用",
                "https://developers.openai.com/api/docs/guides/your-data",
            ),
            src(
                "預付儲值",
                "https://help.openai.com/en/articles/8264644-setting-up-and-managing-prepaid-api-billing",
            ),
        ],
    },
    ProviderGuide {
        id: ProviderId::Mistral,
        free: false,
        summary: "要先儲值才能用 API · ShuoType 尚未實測",
        shared: None,
        rows: &[
            // 方案頁：免費模式不含 API，金鑰會回 402，要開預付儲值或改用含 API 的方案。
            row(
                "免費額度",
                "沒有；免費模式的金鑰不能用 API，要先開預付儲值或改用含 API 的方案",
            ),
            row("信用卡", "要先付款：開預付儲值，或訂閱含 API 的方案"),
            warn("資料用途", "免費模式可能拿來訓練，可以在 Mistral 後台關閉"),
            row("中文", "Voxtral 支援中文；繁體與中英混說官方頁面沒寫明"),
        ],
        sources: &[src(
            "方案與限制",
            "https://docs.mistral.ai/deployment/laplateforme/tier/",
        )],
    },
];

pub fn guide(id: ProviderId) -> Option<&'static ProviderGuide> {
    GUIDE.iter().find(|g| g.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_cloud_provider_has_a_guide_once() {
        for id in ProviderId::ALL {
            let n = GUIDE.iter().filter(|g| g.id == id).count();
            assert_eq!(n, usize::from(id.is_cloud()), "{id:?}");
        }
    }

    #[test]
    fn guide_links_are_official_https_and_rows_are_complete() {
        for g in GUIDE {
            assert!(!g.sources.is_empty(), "{:?} 要附官方來源", g.id);
            for s in g.sources {
                assert!(s.url.starts_with("https://"), "{}", s.url);
                let host = s
                    .url
                    .trim_start_matches("https://")
                    .split('/')
                    .next()
                    .unwrap();
                // 只連官方網域，不放推薦碼或第三方連結。
                assert!(
                    [
                        "aistudio.google.com",
                        "console.groq.com",
                        "deepgram.com",
                        "developers.deepgram.com",
                        "elevenlabs.io",
                        "developers.openai.com",
                        "help.openai.com",
                        "docs.mistral.ai",
                    ]
                    .contains(&host),
                    "{host}"
                );
                assert!(!s.url.contains('?'), "不帶追蹤或推薦參數：{}", s.url);
            }
            let labels: Vec<_> = g.rows.iter().map(|r| r.label).collect();
            assert_eq!(
                labels,
                ["免費額度", "信用卡", "資料用途", "中文"],
                "{:?}",
                g.id
            );
            assert!(g.id.info().key_url.is_some(), "{:?} 要能取得金鑰", g.id);
        }
    }

    #[test]
    fn free_entries_come_first() {
        // 面板依 `free` 分成兩組，有免費額度的要排在前面且連續。
        let first_paid = GUIDE.iter().position(|g| !g.free).unwrap_or(GUIDE.len());
        assert!(GUIDE[first_paid..].iter().all(|g| !g.free));
    }

    #[test]
    fn verified_on_is_a_real_date() {
        assert!(chrono::NaiveDate::parse_from_str(VERIFIED_ON, "%Y-%m-%d").is_ok());
    }

    #[test]
    fn user_facing_text_has_no_developer_wording() {
        // 面板上的字是給使用者看的：查不到就寫「官方頁面沒寫明」，不寫開發用語。
        for g in GUIDE {
            let texts = [g.summary]
                .into_iter()
                .chain(g.shared)
                .chain(g.rows.iter().map(|r| r.value))
                .chain(g.sources.iter().map(|s| s.label));
            for text in texts {
                for word in ["未查證", "未核對", "論壇"] {
                    assert!(!text.contains(word), "{:?}：{text}", g.id);
                }
            }
        }
    }

    #[test]
    fn free_quota_rows_state_concrete_official_terms() {
        let quota = |id: ProviderId| {
            let g = guide(id).unwrap();
            (g.summary, g.rows[0].value)
        };
        // Groq 官方 Rate Limits 頁 Free Plan 表格：whisper 20 RPM、2K RPD、ASH 7.2K、ASD 28.8K。
        let (summary, row) = quota(ProviderId::Groq);
        assert!(
            summary.contains("8 小時") && summary.contains("2,000 次"),
            "{summary}"
        );
        assert!(row.contains("20 次") && row.contains("2,000 次") && row.contains("8 小時"));
        // Gemini 官方沒列免費層數字：寫明去哪裡看、何時重置，不寫推估的數字。
        // 官方寫太平洋時間午夜重置；介面直接換成台灣時間。
        let (summary, row) = quota(ProviderId::Gemini);
        assert!(summary.contains("AI Studio"), "{summary}");
        assert!(
            row.contains("AI Studio") && row.contains("台灣下午 4 點"),
            "{row}"
        );
        assert!(row.chars().count() <= 70, "細節列太長：{row}");
        let counts = row
            .match_indices('次')
            .filter(|(i, _)| row[..*i].trim_end().ends_with(|c: char| c.is_ascii_digit()));
        assert_eq!(counts.count(), 0, "不寫官方沒列的次數：{row}");
    }

    #[test]
    fn only_gemini_claims_a_shared_key() {
        // 新使用者的 AI 整理只能選 Gemini；OpenAI 整理只留給舊設定，不宣稱共用。
        let shared: Vec<_> = GUIDE
            .iter()
            .filter(|g| g.shared.is_some())
            .map(|g| g.id)
            .collect();
        assert_eq!(shared, [ProviderId::Gemini]);
    }
}
