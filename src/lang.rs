//! Language table, service-specific language codes and detection.

use lingua::LanguageDetectorBuilder;
use std::sync::LazyLock;

pub struct Lang {
    pub code: &'static str,
    pub en: &'static str,
    pub zh: &'static str,
}

pub const LANGUAGES: &[Lang] = &[
    Lang {
        code: "zh_cn",
        en: "Simplified Chinese",
        zh: "简体中文",
    },
    Lang {
        code: "zh_tw",
        en: "Traditional Chinese",
        zh: "繁體中文",
    },
    Lang {
        code: "mn_mo",
        en: "Mongolian",
        zh: "蒙古语",
    },
    Lang {
        code: "en",
        en: "English",
        zh: "英语",
    },
    Lang {
        code: "ja",
        en: "Japanese",
        zh: "日语",
    },
    Lang {
        code: "ko",
        en: "Korean",
        zh: "韩语",
    },
    Lang {
        code: "fr",
        en: "French",
        zh: "法语",
    },
    Lang {
        code: "es",
        en: "Spanish",
        zh: "西班牙语",
    },
    Lang {
        code: "ru",
        en: "Russian",
        zh: "俄语",
    },
    Lang {
        code: "de",
        en: "German",
        zh: "德语",
    },
    Lang {
        code: "it",
        en: "Italian",
        zh: "意大利语",
    },
    Lang {
        code: "tr",
        en: "Turkish",
        zh: "土耳其语",
    },
    Lang {
        code: "pt_pt",
        en: "Portuguese",
        zh: "葡萄牙语",
    },
    Lang {
        code: "pt_br",
        en: "Portuguese (Brazil)",
        zh: "葡萄牙语 (巴西)",
    },
    Lang {
        code: "vi",
        en: "Vietnamese",
        zh: "越南语",
    },
    Lang {
        code: "id",
        en: "Indonesian",
        zh: "印尼语",
    },
    Lang {
        code: "th",
        en: "Thai",
        zh: "泰语",
    },
    Lang {
        code: "ms",
        en: "Malay",
        zh: "马来语",
    },
    Lang {
        code: "ar",
        en: "Arabic",
        zh: "阿拉伯语",
    },
    Lang {
        code: "hi",
        en: "Hindi",
        zh: "印地语",
    },
    Lang {
        code: "km",
        en: "Khmer",
        zh: "高棉语",
    },
    Lang {
        code: "mn_cy",
        en: "Mongolian(Cyrillic)",
        zh: "蒙古语(西里尔)",
    },
    Lang {
        code: "nb_no",
        en: "Norwegian Bokmål",
        zh: "书面挪威语",
    },
    Lang {
        code: "nn_no",
        en: "Norwegian Nynorsk",
        zh: "新挪威语",
    },
    Lang {
        code: "fa",
        en: "Persian",
        zh: "波斯语",
    },
    Lang {
        code: "sv",
        en: "Swedish",
        zh: "瑞典语",
    },
    Lang {
        code: "pl",
        en: "Polish",
        zh: "波兰语",
    },
    Lang {
        code: "nl",
        en: "Dutch",
        zh: "荷兰语",
    },
    Lang {
        code: "uk",
        en: "Ukrainian",
        zh: "乌克兰语",
    },
    Lang {
        code: "he",
        en: "Hebrew",
        zh: "希伯来语",
    },
];

pub fn lang_name(code: &str, ui_zh: bool) -> String {
    if code == "auto" {
        return if ui_zh {
            "自动检测".into()
        } else {
            "Auto Detect".into()
        };
    }
    LANGUAGES
        .iter()
        .find(|l| l.code == code)
        .map(|l| if ui_zh { l.zh } else { l.en })
        .unwrap_or(code)
        .to_string()
}

/// Google (used by Google and MyMemory).
pub fn google_code(code: &str) -> &'static str {
    match code {
        "zh_cn" => "zh-CN",
        "zh_tw" => "zh-TW",
        "mn_cy" | "mn_mo" => "mn",
        "en" => "en",
        "ja" => "ja",
        "ko" => "ko",
        "fr" => "fr",
        "es" => "es",
        "ru" => "ru",
        "de" => "de",
        "it" => "it",
        "tr" => "tr",
        "pt_pt" | "pt_br" => "pt",
        "vi" => "vi",
        "id" => "id",
        "th" => "th",
        "ms" => "ms",
        "ar" => "ar",
        "hi" => "hi",
        "km" => "km",
        "nb_no" | "nn_no" => "no",
        "fa" => "fa",
        "sv" => "sv",
        "pl" => "pl",
        "nl" => "nl",
        "uk" => "uk",
        "he" => "he",
        "auto" => "auto",
        _ => "en",
    }
}

/// Lingva language codes.
pub fn lingva_code(code: &str) -> &'static str {
    match code {
        "zh_cn" => "zh",
        "zh_tw" => "zh_HANT",
        "mn_cy" | "mn_mo" => "mn",
        "pt_pt" | "pt_br" => "pt",
        "nb_no" | "nn_no" => "no",
        "auto" => "auto",
        other => google_code(other),
    }
}

pub fn tesseract_code(code: &str) -> &'static str {
    match code {
        "zh_cn" => "chi_sim",
        "zh_tw" => "chi_tra",
        "en" => "eng",
        "ja" => "jpn",
        "ko" => "kor",
        "fr" => "fra",
        "es" => "spa",
        "ru" => "rus",
        "de" => "deu",
        "it" => "ita",
        "tr" => "tur",
        "pt_pt" | "pt_br" => "por",
        "vi" => "vie",
        "id" => "ind",
        "th" => "tha",
        "ms" => "msa",
        "ar" => "ara",
        "hi" => "hin",
        "uk" => "ukr",
        "he" => "heb",
        _ => "eng",
    }
}

static DETECTOR: LazyLock<lingua::LanguageDetector> = LazyLock::new(|| {
    use lingua::Language::*;
    LanguageDetectorBuilder::from_languages(&[
        Chinese, Japanese, English, Korean, French, Spanish, German, Russian, Italian, Portuguese,
        Turkish, Arabic, Vietnamese, Thai, Indonesian, Malay, Hindi, Mongolian, Bokmal, Nynorsk,
        Persian,
    ])
    .build()
});

/// Returns one of the codes above; undetectable text is English, like the original.
pub fn detect(text: &str) -> String {
    use lingua::Language::*;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return "en".into();
    }
    match DETECTOR.detect_language_of(trimmed) {
        Some(Chinese) => chinese_script(trimmed),
        Some(Japanese) => "ja",
        Some(English) => "en",
        Some(Korean) => "ko",
        Some(French) => "fr",
        Some(Spanish) => "es",
        Some(German) => "de",
        Some(Russian) => "ru",
        Some(Italian) => "it",
        Some(Portuguese) => "pt_pt",
        Some(Turkish) => "tr",
        Some(Arabic) => "ar",
        Some(Vietnamese) => "vi",
        Some(Thai) => "th",
        Some(Indonesian) => "id",
        Some(Malay) => "ms",
        Some(Hindi) => "hi",
        Some(Mongolian) => "mn_cy",
        Some(Bokmal) => "nb_no",
        Some(Nynorsk) => "nn_no",
        Some(Persian) => "fa",
        _ => "en",
    }
    .to_string()
}

/// Simplified/Traditional split for text lingua already classified as Chinese.
/// `is_hans_confidence` is NaN when neither table matched (for example `中文`
/// alone); the old behaviour, Simplified, is kept in that case.
fn chinese_script(text: &str) -> &'static str {
    if zhconv::is_hans_confidence(text) < 0.5 {
        "zh_tw"
    } else {
        "zh_cn"
    }
}

/// Target language for a request. The original switches to the second language
/// when the detected source equals the target, so Simplified input with a
/// Simplified target becomes English. Detection now tells Traditional from
/// Simplified, so Traditional input with a Simplified target keeps Simplified
/// and the service converts it instead of translating it to English.
pub fn resolve_target(from: &str, target: &str, detected: &str, second: &str) -> String {
    if from == "auto" && target == detected {
        second.to_string()
    } else {
        target.to_string()
    }
}

/// "Delete newline": joins hyphenated line breaks and collapses whitespace.
pub fn delete_newlines(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '-' && chars.peek().map(|n| n.is_whitespace()).unwrap_or(false) {
            for n in chars.by_ref() {
                if !n.is_whitespace() {
                    out.push(n);
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distinguishes_traditional_from_simplified() {
        assert_eq!(detect("這是繁體中文的測試，請把它變成簡體中文。"), "zh_tw");
        assert_eq!(detect("这是简体中文的测试，请把它变成繁体中文。"), "zh_cn");
        // Shared-only text has no evidence either way and stays Simplified.
        assert_eq!(detect("中文"), "zh_cn");
    }

    #[test]
    fn keeps_the_simplified_target_for_traditional_input() {
        assert_eq!(resolve_target("auto", "zh_cn", "zh_tw", "en"), "zh_cn");
        assert_eq!(resolve_target("auto", "zh_cn", "zh_cn", "en"), "en");
        assert_eq!(resolve_target("zh_tw", "zh_cn", "zh_tw", "en"), "zh_cn");
        assert_eq!(resolve_target("auto", "zh_tw", "zh_tw", "en"), "en");
    }
}
