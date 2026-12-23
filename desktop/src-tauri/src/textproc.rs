//! 確定性文字處理（SPEC §8「不靠 LLM 的部分」），自 prototype/main.py 移植：
//! `_clean_transcript`（CJK 空白清理）、`_apply_dict`（個人字典）、
//! `_to_traditional`（OpenCC s2twp 終盤繁化，ferrous-opencc 純 Rust，SPEC D6）。

use std::sync::OnceLock;

/// 中文數字（含簡體「两、万、亿」）。標點正規化與 AI 整理的數字防呆共用這一張表。
pub(crate) fn is_cjk_numeral(c: char) -> bool {
    matches!(
        c,
        '零' | '〇'
            | '一'
            | '二'
            | '兩'
            | '两'
            | '三'
            | '四'
            | '五'
            | '六'
            | '七'
            | '八'
            | '九'
            | '十'
            | '百'
            | '千'
            | '萬'
            | '万'
            | '億'
            | '亿'
    )
}

fn is_cjk(c: char) -> bool {
    ('\u{4e00}'..='\u{9fff}').contains(&c)
}

/// CJK 標點與全形符號區（對應 prototype 的 　-〿、＀-￯、 -⁯）
fn is_cjk_punct(c: char) -> bool {
    ('\u{3000}'..='\u{303f}').contains(&c)
        || ('\u{ff00}'..='\u{ffef}').contains(&c)
        || ('\u{2000}'..='\u{206f}').contains(&c)
}

/// 移植 `_clean_transcript` 的四條規則（原版用 lookaround regex，這裡手寫等價邏輯）：
/// 1. 兩個 CJK 字之間的空白 → 刪
/// 2. CJK 標點前的空白 → 刪
/// 3. CJK 標點後的空白 → 刪
/// 4. 連續空白 → 一個；頭尾 trim
pub fn clean_transcript(text: &str) -> String {
    let chars: Vec<char> = text.trim().chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c != ' ' {
            out.push(c);
            i += 1;
            continue;
        }
        // 一段連續空白：找前後的非空白字元決定去留
        let mut j = i;
        while j < chars.len() && chars[j] == ' ' {
            j += 1;
        }
        let prev = out.chars().last();
        let next = chars.get(j).copied();
        let drop_space = match (prev, next) {
            (Some(p), Some(n)) => (is_cjk(p) && is_cjk(n)) || is_cjk_punct(n) || is_cjk_punct(p),
            _ => true, // 頭尾空白
        };
        if !drop_space {
            out.push(' ');
        }
        i = j;
    }
    out
}

/// 個人字典替換（寬鬆匹配）：忽略大小寫；條目裡的空白可對應文本中零或多個
/// 空白——Whisper 對 CJK 夾雜的英文詞常把 "My Torch" 黏成 "MyTorch"，
/// 字面比對會漏掉（實測踩到）。
///
/// 全程只掃描原始文本一次，避免某條替換結果再次觸發後續條目；同位置有重疊時
/// 優先採用覆蓋較長原文的條目。ASCII 英數邊緣需落在 token boundary，避免
/// `GBT` 誤改 `XGBT2`。替換值永遠使用使用者指定的原始大小寫。
pub fn apply_dict(text: &str, dict: &[(String, String)]) -> String {
    let entries: Vec<(Vec<char>, &str)> = dict
        .iter()
        .filter_map(|(wrong, right)| {
            let key: Vec<char> = wrong.trim().chars().collect();
            (!key.is_empty()).then_some((key, right.as_str()))
        })
        .collect();
    if entries.is_empty() {
        return text.to_string();
    }

    let tc: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < tc.len() {
        let mut best: Option<(usize, &str)> = None;
        for (key, right) in &entries {
            if let Some(end) = match_loose_at(&tc, i, key) {
                if !has_ascii_token_boundaries(&tc, i, end, key) {
                    continue;
                }
                // 較長匹配優先；同長度保留字典原順序，結果可預測。
                if best.map(|(best_end, _)| end > best_end).unwrap_or(true) {
                    best = Some((end, *right));
                }
            }
        }

        match best {
            Some((end, right)) => {
                out.push_str(right);
                i = end;
            }
            None => {
                out.push(tc[i]);
                i += 1;
            }
        }
    }
    out
}

fn is_ascii_token_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// 純 ASCII 且含英數的 key，對應原文必須位於 ASCII token 邊界。
/// CJK／混合語言條目不加邊界限制，維持既有可在連續中文字串內替換的行為。
fn has_ascii_token_boundaries(text: &[char], start: usize, end: usize, key: &[char]) -> bool {
    let ascii_key =
        key.iter().all(|c| c.is_ascii()) && key.iter().any(|c| c.is_ascii_alphanumeric());
    if !ascii_key {
        return true;
    }

    let left_ok = start == 0 || !is_ascii_token_char(text[start - 1]);
    let right_ok = end == text.len() || !is_ascii_token_char(text[end]);
    left_ok && right_ok
}

/// 從 tc[start] 起嘗試匹配 key：key 的空白 → 文本零或多個空白；其餘字元不分大小寫。
/// 匹配成功回傳結束位置（exclusive）。
fn match_loose_at(tc: &[char], start: usize, kc: &[char]) -> Option<usize> {
    let mut i = start;
    for &k in kc {
        if k.is_whitespace() {
            while i < tc.len() && tc[i].is_whitespace() {
                i += 1;
            }
            continue;
        }
        if i >= tc.len() || tc[i].to_lowercase().ne(k.to_lowercase()) {
            return None;
        }
        i += 1;
    }
    Some(i)
}

/// 辨識結果的確定性後處理：清理空白 → 繁化 → 統一標點。順序只在這裡定義。
pub fn base_text(raw: &str) -> String {
    normalize_cjk_punct(&to_traditional(&clean_transcript(raw)))
}

/// AX 的文字範圍以 UTF-16 code unit 計；換算成 UTF-8 byte 位置。
/// 位置落在代理對中間或超出字串時回 None（fail closed），不可誤當字元或 byte 位置。
pub(crate) fn utf16_byte(text: &str, offset: usize) -> Option<usize> {
    let mut units = 0;
    for (byte, c) in text.char_indices() {
        if units == offset {
            return Some(byte);
        }
        units += c.len_utf16();
        if units > offset {
            return None;
        }
    }
    (units == offset).then_some(text.len())
}

/// CJK 標點正規化：中文語境裡的半形標點 → 全形（Whisper 常吐半形逗號）。
/// 轉換時機（其餘一律不動，避免誤傷 "3.14"、"3,000"、"Node.js"、URL 等）：
/// - 前一字是 CJK，且下一字不是 ASCII 英數；
/// - 前一字是英數、下一個非空白字是 CJK（「API,然後」）——句點另排除縮寫（Dr.、e.g.、J.）；
/// - 前一字是英數、後面只剩空白，且整段含中文的句尾 `.?!`（「我們用 Python.」）。
///
/// 轉成全形後，若後面接的是 CJK，中間的空白一併移除（全形標點自帶間距）。
pub fn normalize_cjk_punct(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let has_cjk = chars.iter().any(|&c| is_cjk(c));
    let mut out = String::with_capacity(text.len() + 8);
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let Some(full) = fullwidth_punct(c) else {
            out.push(c);
            i += 1;
            continue;
        };
        let prev = i.checked_sub(1).map(|p| chars[p]);
        let next = chars.get(i + 1).copied();
        // 下一個非空白字（跳過半形空白）
        let after_space = chars[i + 1..]
            .iter()
            .position(|&n| n != ' ')
            .map(|k| i + 1 + k);
        let next_solid = after_space.map(|k| chars[k]);
        let prev_cjk = prev.is_some_and(is_cjk);
        let prev_alnum = prev.is_some_and(|p| p.is_ascii_alphanumeric());
        // CJK 數字間的半形句點是小數點/版本號（review 反例：
        // 「三.五」「二.七.一」），不是句尾——保留半形
        let cjk_decimal =
            c == '.' && prev.is_some_and(is_cjk_numeral) && next.is_some_and(is_cjk_numeral);
        // 連續句點是刪節號（「等一下...好」），整串保留半形
        let ellipsis = c == '.' && (next == Some('.') || prev == Some('.'));
        // 行首「1. 」是編號清單（AI 整理的輸出），不是句尾。
        if c == '.' && is_line_start_list_marker(&chars, i) {
            out.push(c);
            i += 1;
            continue;
        }
        // 中文句子裡夾在兩個英文詞之間的逗號（Whisper 常輸出「跑Training,Batch Size設成32」）：
        // 同一子句前後都有中文才轉；純英文子句（「我說：Hello, how are you?」）與千分位不動。
        let comma_in_cjk_clause = c == ','
            && prev.is_some_and(|p| p.is_ascii_alphabetic())
            && next_solid.is_some_and(|n| n.is_ascii_alphabetic())
            && clause_has_cjk(chars[..i].iter().rev())
            && clause_has_cjk(chars[i + 1..].iter());
        let convert = if ellipsis {
            false
        } else if comma_in_cjk_clause {
            true
        } else if prev_cjk {
            !next.is_some_and(|n| n.is_ascii_alphanumeric()) && !cjk_decimal
        } else if prev_alnum {
            let before_cjk = next_solid.is_some_and(is_cjk);
            let at_end = next_solid.is_none() && has_cjk && matches!(c, '.' | '?' | '!');
            (before_cjk || at_end) && !(c == '.' && ends_with_abbreviation(&chars[..i]))
        } else {
            false
        };
        if !convert {
            out.push(c);
            i += 1;
            continue;
        }
        out.push(full);
        i += 1;
        if next_solid.is_some_and(is_cjk) || comma_in_cjk_clause {
            // 跳過全形標點與中文之間的空白
            i = after_space.unwrap_or(i);
        }
    }
    out
}

/// `chars[at]` 是否為行首清單編號的標點：行首（可有縮排）1～3 位數字，後面接空白，
/// 例如「1. 修 bug」「  12) 寫測試」。
fn is_line_start_list_marker(chars: &[char], at: usize) -> bool {
    if !chars
        .get(at + 1)
        .is_some_and(|&n| matches!(n, ' ' | '\t' | '\u{3000}'))
    {
        return false;
    }
    let digits = chars[..at]
        .iter()
        .rev()
        .take_while(|c| c.is_ascii_digit())
        .count();
    if !(1..=3).contains(&digits) {
        return false;
    }
    chars[..at - digits]
        .iter()
        .rev()
        .find(|&&c| !matches!(c, ' ' | '\t' | '\u{3000}'))
        .is_none_or(|&c| c == '\n')
}

/// 往一個方向找，到子句邊界（句末、分號、冒號、引號、換行）前有沒有中文字。
fn clause_has_cjk<'a>(mut it: impl Iterator<Item = &'a char>) -> bool {
    it.try_for_each(|&c| {
        if is_cjk(c) {
            Err(true)
        } else if matches!(
            c,
            '。' | '！'
                | '？'
                | '；'
                | '：'
                | '.'
                | '!'
                | '?'
                | ';'
                | ':'
                | '\n'
                | '「'
                | '」'
                | '"'
                | '“'
                | '”'
        ) {
            Err(false)
        } else {
            Ok(())
        }
    })
    .err()
    .unwrap_or(false)
}

fn fullwidth_punct(c: char) -> Option<char> {
    Some(match c {
        ',' => '，',
        '.' => '。',
        '?' => '？',
        '!' => '！',
        ';' => '；',
        ':' => '：',
        _ => return None,
    })
}

/// 句點前的英文詞是否為縮寫或姓名縮寫（Dr.、e.g.、J.），這類句點不是句尾。
fn ends_with_abbreviation(before: &[char]) -> bool {
    let word: String = before
        .iter()
        .rev()
        .take_while(|c| c.is_ascii_alphabetic() || **c == '.')
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    let lower = word.to_ascii_lowercase();
    lower.len() == 1
        || lower.contains('.')
        || matches!(
            lower.as_str(),
            "mr" | "mrs" | "ms" | "dr" | "st" | "vs" | "etc" | "inc" | "ltd" | "co" | "jr" | "sr"
        )
}

/// OpenCC s2twp：確定性簡轉繁（台灣用語）。初始化失敗時原樣返回（不阻擋聽寫）。
/// 正體與簡體都合法的字：OpenCC `STCharacters` 中一對多、且候選包含自身者
/// （「只」→只／隻／祇、「干」→幹／乾／干、「里」→裏／里、「台」→臺／檯／颱／台…）。
/// 它們單獨出現不足以判定整段是簡體；拿它們當轉換觸發條件會把正體改壞。
const DUAL_SCRIPT_CHARS: &str = "㐹万丑丰了于云亘仆仇价仿伙余佛佣俊修借僵克党冬准凌几凶出划刮制千升卜占卷厂厘只台叶吁吃合吊同后向周咨咸咽哄唇喂噪回困夫夸奸姜娘它家尸局岩岳巨布帘席干幸广庵弦彩征御志念恤愈愿戚才扎托扣折抵拐挂挨挽据搜斗旋昆暗曲朱朴杆杠杯杰松板极柜栗核梁欲沈沾泛注涂涌淀游漓熏玩璇症皂矩确私秋种筑系胄背胜胡腊腌膻致舍芸苔苹范荐蒙蔑虫蚝蜡蝎表谷跖辟适郁酸采里雕面";

/// 逐字判斷用的 s2t（不帶詞組表）；第一次使用時建立，之後共用。
fn s2t() -> &'static Option<ferrous_opencc::OpenCC> {
    static S2T: OnceLock<Option<ferrous_opencc::OpenCC>> = OnceLock::new();
    S2T.get_or_init(|| {
        ferrous_opencc::OpenCC::from_config(ferrous_opencc::config::BuiltinConfig::S2t)
            .map_err(|_e| tracing::warn!("opencc s2t init failed: [details omitted]"))
            .ok()
    })
}

/// 實際轉換用的 s2twp；第一次使用時建立，之後共用。
fn s2twp() -> &'static Option<ferrous_opencc::OpenCC> {
    static OPENCC: OnceLock<Option<ferrous_opencc::OpenCC>> = OnceLock::new();
    OPENCC.get_or_init(|| {
        ferrous_opencc::OpenCC::from_config(ferrous_opencc::config::BuiltinConfig::S2twp)
            .map_err(|_e| tracing::warn!("opencc init failed: [details omitted]"))
            .ok()
    })
}

/// 啟動時在背景先建好兩份 OpenCC 字典，第一次聽寫不必等。建立失敗的處理與第一次使用時相同。
pub fn warm_up() {
    let _ = s2t();
    let _ = s2twp();
}

/// 是否含「明確簡體字」（不含雙義字）。
///
/// s2twp 的前提是輸入為簡體；對已經是正體的文字硬轉會過度轉換——實測
/// 「不是只會有一個」→「不是隻會有一個」、「干擾」→「幹擾」、「聯繫」→「聯絡」。
/// 因此只有偵測到明確簡體字時才做轉換。逐字比對用不帶詞組表的 s2t，
/// 避免詞組表本身的替換造成誤判。
fn has_simplified(text: &str) -> bool {
    let Some(cc) = s2t() else { return false };
    let mut buf = [0u8; 4];
    for c in text.chars() {
        if !is_cjk(c) || DUAL_SCRIPT_CHARS.contains(c) {
            continue;
        }
        let s: &str = c.encode_utf8(&mut buf);
        if cc.convert(s) != s {
            return true;
        }
    }
    false
}

pub fn to_traditional(text: &str) -> String {
    if !has_simplified(text) {
        return text.to_string();
    }
    match s2twp() {
        Some(cc) => {
            let (protected, had_adverb_zhi) = protect_adverb_zhi(text);
            let out = fix_opencc_phrases(cc.convert(&protected));
            if had_adverb_zhi {
                out.replace(ZHI_PLACEHOLDER, "只")
            } else {
                out
            }
        }
        None => text.to_string(),
    }
}

/// OpenCC 台灣詞彙表裡不符合台灣慣用的對應，轉完再改回來。
/// 「权限」被轉成「許可權」（Deepgram 多語模式輸出簡體時實際遇到）。
fn fix_opencc_phrases(text: String) -> String {
    const FIXES: [(&str, &str); 1] = [("許可權", "權限")];
    FIXES.iter().fold(text, |t, (from, to)| {
        if t.contains(from) {
            t.replace(from, to)
        } else {
            t
        }
    })
}

/// 私用區字元，OpenCC 原樣保留。
const ZHI_PLACEHOLDER: char = '\u{E000}';

/// s2twp 的詞組表會把副詞「只」轉成量詞「隻」（實測「不是只会」→「不是隻會」）。
/// 前一字是數字或指示詞（一只、两只、这只）時定為「隻」，其餘一律保留「只」。
///
/// 例外：「这只是」「那只有」「这只能」的「只」是副詞，比「這隻（動物）是…」常見得多；
/// 「万一只剩」「唯一只有」的「一」也不是數量。這兩種看後一個字是不是常接在副詞
/// 「只」後面的動詞來判斷。數字後面不套用（「一只会飞的鸟」是量詞）。少數句子兩種讀法
/// 都通（「这只是公的」），取常見的副詞讀法。
fn protect_adverb_zhi(text: &str) -> (String, bool) {
    const MEASURE_PREFIX: &str = "一二两兩三四五六七八九十几幾百千万萬每某半这這那哪";
    const DEMONSTRATIVE: &str = "这這那";
    /// 「万一」「唯一」「统一」「之一」：這裡的「一」不是數量。
    const NON_COUNT_BEFORE_YI: &str = "万萬唯统統之";
    /// 常直接接在副詞「只」後面的字；刻意不收「可」「好」「在」「不」這類
    /// 也常出現在「這隻可愛的／在睡覺的…」的字。
    const ADVERB_NEXT: &str =
        "是有能会會要剩需算限用对對让讓给給为為说說代适適针針占佔关關属屬够夠须須应應该該";
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut protected = false;
    for (i, &c) in chars.iter().enumerate() {
        if c != '只' {
            out.push(c);
            continue;
        }
        let prev = i.checked_sub(1).map(|j| chars[j]);
        let before_prev = i.checked_sub(2).map(|j| chars[j]);
        let next_is_adverbial = chars.get(i + 1).is_some_and(|n| ADVERB_NEXT.contains(*n));
        let after_measure_prefix = prev.is_some_and(|p| {
            p.is_ascii_digit() || ('０'..='９').contains(&p) || MEASURE_PREFIX.contains(p)
        });
        let adverb_despite_prefix = next_is_adverbial
            && (prev.is_some_and(|p| DEMONSTRATIVE.contains(p))
                || (prev == Some('一')
                    && before_prev.is_some_and(|b| NON_COUNT_BEFORE_YI.contains(b))));
        if after_measure_prefix && !adverb_despite_prefix {
            // 量詞：OpenCC 對「一只手」「3只猫」不一定會轉，這裡直接定成「隻」。
            out.push('隻');
        } else {
            out.push(ZHI_PLACEHOLDER);
            protected = true;
        }
    }
    (out, protected)
}

#[cfg(test)]
mod tests {
    #[test]
    fn opencc_permission_phrase_stays_taiwanese() {
        assert_eq!(to_traditional("先确认麦克风权限"), "先確認麥克風權限");
        assert_eq!(to_traditional("使用者权限设定"), "使用者權限設定");
    }

    #[test]
    fn comma_between_english_words_in_chinese_clause_becomes_fullwidth() {
        assert_eq!(
            normalize_cjk_punct("請用PiTorch跑Training,Batch Size設成32。"),
            "請用PiTorch跑Training，Batch Size設成32。"
        );
        assert_eq!(
            normalize_cjk_punct("用 React, Vue 跟 Svelte 都可以"),
            "用 React，Vue 跟 Svelte 都可以"
        );
        // 不動：純英文子句、千分位、純英文句子。
        assert_eq!(
            normalize_cjk_punct("我說：Hello, how are you? 然後"),
            "我說：Hello, how are you？然後"
        );
        assert_eq!(normalize_cjk_punct("總共1,000元"), "總共1,000元");
        assert_eq!(normalize_cjk_punct("Hello, world"), "Hello, world");
    }

    use super::*;

    #[test]
    fn clean_removes_spaces_between_cjk() {
        assert_eq!(clean_transcript("你好 世界"), "你好世界");
        assert_eq!(clean_transcript("你好  世界  再見"), "你好世界再見");
    }

    #[test]
    fn clean_keeps_spaces_around_latin() {
        assert_eq!(clean_transcript("用 PyTorch 跑 訓練"), "用 PyTorch 跑訓練");
        assert_eq!(clean_transcript("run the test"), "run the test");
    }

    #[test]
    fn clean_removes_spaces_around_cjk_punct() {
        assert_eq!(clean_transcript("你好 ，世界"), "你好，世界");
        assert_eq!(clean_transcript("你好， 世界"), "你好，世界");
        assert_eq!(clean_transcript("好。 然後"), "好。然後");
    }

    #[test]
    fn clean_collapses_spaces_and_trims() {
        assert_eq!(clean_transcript("  hello   world  "), "hello world");
    }

    #[test]
    fn base_text_cleans_then_converts_then_normalizes_punctuation() {
        let raw = "  这个 软件,很好用. ";
        assert_eq!(
            base_text(raw),
            normalize_cjk_punct(&to_traditional(&clean_transcript(raw)))
        );
        assert_eq!(base_text(raw), "這個軟體，很好用。");
        assert_eq!(base_text("用 PyTorch 跑 訓練"), "用 PyTorch 跑訓練");
        assert_eq!(base_text("   "), "");
    }

    /// 😀 在 UTF-16 佔兩個 unit、UTF-8 佔四個 byte；中文字各佔一個 unit、三個 byte。
    #[test]
    fn utf16_offsets_map_to_byte_offsets_and_split_surrogates_fail_closed() {
        let text = "a😀中b";
        assert_eq!(utf16_byte(text, 0), Some(0));
        assert_eq!(utf16_byte(text, 1), Some(1));
        assert_eq!(utf16_byte(text, 2), None); // 代理對中間
        assert_eq!(utf16_byte(text, 3), Some(5));
        assert_eq!(utf16_byte(text, 4), Some(8));
        assert_eq!(utf16_byte(text, 5), Some(9)); // 字串尾端
        assert_eq!(utf16_byte(text, 6), None); // 超出字串
        assert_eq!(utf16_byte("", 0), Some(0));
        assert_eq!(utf16_byte("", 1), None);
    }

    #[test]
    fn dict_replaces_both_cases() {
        let d = vec![
            ("GBT".into(), "GPT".into()),
            ("My Torch".into(), "PyTorch".into()),
        ];
        assert_eq!(apply_dict("我用 GBT 寫 code", &d), "我用 GPT 寫 code");
        assert_eq!(apply_dict("gbt 很好用", &d), "GPT 很好用");
        assert_eq!(apply_dict("My Torch 訓練", &d), "PyTorch 訓練");
    }

    // Whisper 把 CJK 夾雜的英文詞黏起來或改大小寫時仍要命中（transcribe_file 實測踩到）
    #[test]
    fn dict_matches_spaceless_and_mixed_case() {
        let d = vec![
            ("GBT".into(), "GPT".into()),
            ("My Torch".into(), "PyTorch".into()),
        ];
        assert_eq!(apply_dict("我們用MyTorch跑訓練", &d), "我們用PyTorch跑訓練");
        assert_eq!(apply_dict("用 my  torch 跑", &d), "用 PyTorch 跑");
        assert_eq!(apply_dict("Gbt 也可以", &d), "GPT 也可以");
    }

    #[test]
    fn dict_preserves_canonical_case_and_ascii_token_boundaries() {
        let d = vec![
            ("gbt".into(), "GPT".into()),
            ("my torch".into(), "PyTorch".into()),
        ];
        assert_eq!(
            apply_dict("gbt GBT2 XGBT gbt_name (GbT)", &d),
            "GPT GBT2 XGBT gbt_name (GPT)"
        );
        assert_eq!(apply_dict("MyTorch NotMyTorch", &d), "PyTorch NotMyTorch");

        let punct = vec![("C++".into(), "cpp".into())];
        assert_eq!(apply_dict("C++ C++20 XC++", &punct), "cpp C++20 XC++");
    }

    #[test]
    fn dict_uses_longest_overlap_and_does_not_cascade() {
        let overlap = vec![
            ("GPT".into(), "short".into()),
            ("GPT-4".into(), "GPT-4o".into()),
        ];
        assert_eq!(apply_dict("GPT-4 and GPT", &overlap), "GPT-4o and short");
        let reversed: Vec<_> = overlap.into_iter().rev().collect();
        assert_eq!(apply_dict("GPT-4 and GPT", &reversed), "GPT-4o and short");

        let cascade = vec![("GBT".into(), "GPT".into()), ("GPT".into(), "wrong".into())];
        assert_eq!(apply_dict("GBT", &cascade), "GPT");
    }

    #[test]
    fn dict_keeps_cjk_substring_matching() {
        let d = vec![("蘋果".into(), "Apple".into())];
        assert_eq!(apply_dict("紅蘋果汁", &d), "紅Apple汁");
    }

    #[test]
    fn punct_normalizes_after_cjk() {
        assert_eq!(
            normalize_cjk_punct("今天天氣很好,我們來測試."),
            "今天天氣很好，我們來測試。"
        );
        assert_eq!(normalize_cjk_punct("真的嗎?太好了!"), "真的嗎？太好了！");
    }

    #[test]
    fn punct_leaves_ascii_context_alone() {
        assert_eq!(normalize_cjk_punct("圓周率是3.14"), "圓周率是3.14");
        // CJK 數字間的小數點/版本號不是句尾（review 反例）
        assert_eq!(normalize_cjk_punct("比例是三.五"), "比例是三.五");
        assert_eq!(normalize_cjk_punct("版本二.七.一"), "版本二.七.一");
        // 但 CJK 數字後真正的句尾仍要轉
        assert_eq!(normalize_cjk_punct("總共有三."), "總共有三。");
        assert_eq!(normalize_cjk_punct("run test,ing now"), "run test,ing now");
        assert_eq!(
            normalize_cjk_punct("網址是 example.com"),
            "網址是 example.com"
        );
        // 前後都是英數 → 不動
        assert_eq!(normalize_cjk_punct("價格 3,000 元"), "價格 3,000 元");
        assert_eq!(normalize_cjk_punct("用 Node.js 寫"), "用 Node.js 寫");
    }

    #[test]
    fn punct_converts_at_end_of_cjk_sentence_before_space() {
        // 全形標點自帶間距，後面接中文時多餘的空白一併拿掉
        assert_eq!(
            normalize_cjk_punct("先做這個, 再做那個"),
            "先做這個，再做那個"
        );
    }

    #[test]
    fn punct_after_english_word_before_cjk_becomes_fullwidth() {
        // Groq Whisper 實測：「我今天用Python寫了一個API,然後部署到GitHub上面」
        assert_eq!(
            normalize_cjk_punct("寫了一個API,然後部署到GitHub上面"),
            "寫了一個API，然後部署到GitHub上面"
        );
        assert_eq!(
            normalize_cjk_punct("用 PyTorch, 跑訓練"),
            "用 PyTorch，跑訓練"
        );
        assert_eq!(
            normalize_cjk_punct("你看過 ShuoType?我覺得不錯"),
            "你看過 ShuoType？我覺得不錯"
        );
        assert_eq!(
            normalize_cjk_punct("總共 3 個,其中 2 個壞了"),
            "總共 3 個，其中 2 個壞了"
        );
        assert_eq!(normalize_cjk_punct("測到 v2,再來看"), "測到 v2，再來看");
        assert_eq!(
            normalize_cjk_punct("部署到 GitHub.明天開會"),
            "部署到 GitHub。明天開會"
        );
    }

    #[test]
    fn punct_after_english_word_at_end_of_chinese_text() {
        assert_eq!(normalize_cjk_punct("我們用 Python."), "我們用 Python。");
        assert_eq!(normalize_cjk_punct("你會用 Rust?"), "你會用 Rust？");
        // 整段沒有中文 → 不動
        assert_eq!(normalize_cjk_punct("I use Python."), "I use Python.");
        assert_eq!(normalize_cjk_punct("Hello, world"), "Hello, world");
    }

    #[test]
    fn punct_keeps_ellipsis() {
        assert_eq!(normalize_cjk_punct("等一下...好"), "等一下...好");
        assert_eq!(normalize_cjk_punct("好的...然後"), "好的...然後");
        assert_eq!(normalize_cjk_punct("等一下..."), "等一下...");
    }

    /// 迴歸（2026-12-05 審查）：AI 整理排好的編號清單，行首「1. 」不是句尾，
    /// 不可變成「1。修 bug」。
    #[test]
    fn punct_keeps_line_start_list_markers() {
        assert_eq!(
            normalize_cjk_punct("1. 修 bug\n2. 寫測試"),
            "1. 修 bug\n2. 寫測試"
        );
        assert_eq!(
            normalize_cjk_punct("開會前先做三件事：\n1. Fix bug\n2. 寫測試\n10. 更新 README"),
            "開會前先做三件事：\n1. Fix bug\n2. 寫測試\n10. 更新 README"
        );
        assert_eq!(
            normalize_cjk_punct("  1) 修 bug\n  2. 寫測試,再部署"),
            "  1) 修 bug\n  2. 寫測試，再部署"
        );
        // 不在行首的仍照舊：句中數字後的句點是句尾。
        assert_eq!(normalize_cjk_punct("總共 3. 明天再說"), "總共 3。明天再說");
        // 行首但後面沒有空白、或超過三位數，不當清單。
        assert_eq!(normalize_cjk_punct("2026.明天開會"), "2026。明天開會");
    }

    #[test]
    fn punct_keeps_abbreviation_periods() {
        assert_eq!(normalize_cjk_punct("請問 Dr.王在嗎"), "請問 Dr.王在嗎");
        assert_eq!(normalize_cjk_punct("例如 e.g.這樣"), "例如 e.g.這樣");
        assert_eq!(normalize_cjk_punct("簽名 J.陳"), "簽名 J.陳");
    }

    #[test]
    fn opencc_converts_simplified_to_taiwan_traditional() {
        let out = to_traditional("软件测试");
        assert_eq!(out, "軟體測試"); // s2twp：軟件→軟體（台灣用語）
    }

    #[test]
    fn opencc_leaves_traditional_untouched() {
        assert_eq!(to_traditional("我們用繁體中文"), "我們用繁體中文");
    }

    /// 迴歸：輸入已是正體時，s2twp 的詞組表仍會把「不是只會」轉成「不是隻會」
    /// （中英夾雜的句子也一樣）。
    #[test]
    fn opencc_does_not_over_convert_traditional_text() {
        assert_eq!(
            to_traditional("這個Figma檔案不是只會有一個頁面嗎？"),
            "這個Figma檔案不是只會有一個頁面嗎？"
        );
        assert_eq!(to_traditional("干擾很嚴重"), "干擾很嚴重");
        assert_eq!(to_traditional("聯繫我"), "聯繫我");
        assert_eq!(to_traditional("這一里路"), "這一里路");
    }

    /// 迴歸（2026-11-13 Groq 實測）：簡體輸入「不是只会」被 s2twp 詞組表轉成「不是隻會」。
    /// 「隻」只在量詞時正確；副詞「只」要保留。
    #[test]
    fn opencc_keeps_adverb_zhi_in_simplified_input() {
        assert_eq!(
            to_traditional("这个Figma档案不是只会有一个页面吗?"),
            "這個Figma檔案不是只會有一個頁面嗎?"
        );
        assert_eq!(to_traditional("他不只说了一句"), "他不只說了一句");
        assert_eq!(to_traditional("只要你来"), "只要你來");
        // 量詞仍轉成「隻」。
        assert_eq!(to_traditional("一只猫"), "一隻貓");
        assert_eq!(to_traditional("两只狗"), "兩隻狗");
        assert_eq!(to_traditional("这只鸟"), "這隻鳥");
        assert_eq!(to_traditional("3只猫"), "3隻貓");
        // 數字後面接動詞仍是量詞。
        assert_eq!(to_traditional("一只会飞的鸟"), "一隻會飛的鳥");
        assert_eq!(to_traditional("这只可爱的猫"), "這隻可愛的貓");
        // 迴歸（2026-11-21 審查）：指示詞後面的副詞「只」不可變成「隻」。
        assert_eq!(to_traditional("这只是一个测试"), "這只是一個測試");
        assert_eq!(to_traditional("那只是误会"), "那只是誤會");
        assert_eq!(to_traditional("这只能说明一件事"), "這只能說明一件事");
        assert_eq!(to_traditional("那只有一个办法"), "那只有一個辦法");
        assert_eq!(to_traditional("万一只剩一个"), "萬一只剩一個");
        assert_eq!(to_traditional("唯一只有他来"), "唯一只有他來");
    }

    /// 雙義字不可讓判定器誤以為整段是簡體，但真的有簡體字時仍要轉。
    #[test]
    fn has_simplified_ignores_dual_script_chars() {
        assert!(!has_simplified("只會有一個"));
        assert!(!has_simplified("干擾"));
        assert!(!has_simplified("Figma 是什麼"));
        assert!(has_simplified("这是简体"));
        assert!(has_simplified("请不吝点赞"));
    }

    /// LLM 若吐出簡體，終盤仍必須繁化（SPEC D6 的核心保證不能被閘門破壞）。
    #[test]
    fn opencc_still_converts_when_simplified_present() {
        assert_eq!(to_traditional("重点是当成一个"), "重點是當成一個");
        assert_eq!(to_traditional("这个软件"), "這個軟體");
    }
}
