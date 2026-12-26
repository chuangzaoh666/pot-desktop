//! Translation engines. All are keyless: MyMemory, Google's web endpoint, Bing's Edge
//! endpoint, and a small offline English/Chinese dictionary.

use crate::config::Config;
use crate::lang;
use serde_json::{Value, json};
use std::time::Duration;

pub struct EngineInfo {
    pub key: &'static str,
    pub name: &'static str,
    pub zh: &'static str,
    pub color: u32,
    pub badge: &'static str,
}

pub const ENGINES: &[EngineInfo] = &[
    EngineInfo {
        key: "mymemory",
        name: "MyMemory",
        zh: "MyMemory 翻译",
        color: 0x2f6feb,
        badge: "M",
    },
    EngineInfo {
        key: "google",
        name: "Google Translate",
        zh: "谷歌翻译",
        color: 0x4285f4,
        badge: "G",
    },
    EngineInfo {
        key: "bing",
        name: "Bing Translator",
        zh: "必应翻译",
        color: 0x00897b,
        badge: "B",
    },
    EngineInfo {
        key: "local",
        name: "Local Dictionary",
        zh: "本地词典",
        color: 0x7c5cff,
        badge: "文",
    },
];

pub fn engine_info(key: &str) -> &'static EngineInfo {
    ENGINES.iter().find(|e| e.key == key).unwrap_or(&ENGINES[0])
}

/// Name, colour and badge for any service key, including installed plugins.
pub fn service_style(key: &str) -> (String, u32, String) {
    let name = crate::plugin::service_name(key);
    if crate::plugin::is_plugin_key(name) {
        if let Some(plugin) = crate::plugin::find_any(name) {
            return (plugin.title(), plugin.color(), plugin.badge());
        }
        return (name.to_string(), 0x555555, "P".into());
    }
    let info = engine_info(name);
    (info.name.to_string(), info.color, info.badge.to_string())
}

fn agent(proxy: Option<(String, u16)>) -> ureq::Agent {
    let mut builder = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(8))
        .timeout_read(Duration::from_secs(20))
        .timeout_write(Duration::from_secs(20));
    if let Some((host, port)) = proxy {
        if let Ok(p) = ureq::Proxy::new(format!("http://{host}:{port}")) {
            builder = builder.proxy(p);
        }
    }
    builder.build()
}

fn proxy_of(cfg: &Config) -> Option<(String, u16)> {
    if !cfg.proxy_enable || cfg.proxy_host.trim().is_empty() {
        return None;
    }
    let port = cfg.proxy_port.trim().parse::<u16>().unwrap_or(8080);
    Some((cfg.proxy_host.trim().to_string(), port))
}

fn http_error(status: u16, body: &str) -> String {
    format!("Http Request Error\nHttp Status: {status}\n{body}")
}

fn read_body(resp: Result<ureq::Response, ureq::Error>) -> Result<(u16, String), String> {
    match resp {
        Ok(r) => {
            let status = r.status();
            let body = r.into_string().unwrap_or_default();
            Ok((status, body))
        }
        Err(ureq::Error::Status(code, r)) => {
            let body = r.into_string().unwrap_or_default();
            Err(http_error(code, &body))
        }
        Err(e) => Err(format!("Network error: {e}")),
    }
}

/// Translates `text` from `from` (may be "auto") to `to`. `detected` is used when the
/// source is automatic.
pub fn translate(
    engine: &str,
    text: &str,
    from: &str,
    to: &str,
    detected: &str,
    cfg: &Config,
) -> Result<String, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("Nothing to translate".into());
    }
    if crate::plugin::is_plugin_key(engine) {
        return crate::plugin::translate(engine, text, from, to, detected, cfg);
    }
    match engine {
        "local" => local_translate(text, from, to, detected),
        "mymemory" => mymemory_translate(text, from, to, detected, cfg),
        "google" => google_translate(text, from, to, cfg),
        "bing" => bing_translate(text, from, to, cfg),
        other => Err(format!("Unknown service: {other}")),
    }
}

fn mymemory_translate(
    text: &str,
    from: &str,
    to: &str,
    detected: &str,
    cfg: &Config,
) -> Result<String, String> {
    if text.chars().count() > 500 {
        return Err("MyMemory accepts up to 500 characters per request".into());
    }
    let from_code = if from == "auto" { detected } else { from };
    let source = lang::google_code(from_code);
    let target = lang::google_code(to);
    if source == target {
        return Ok(text.to_string());
    }
    let url = format!(
        "{}/get?q={}&langpair={}|{}",
        cfg.mymemory_url.trim_end_matches('/'),
        urlencoding::encode(text),
        urlencoding::encode(source),
        urlencoding::encode(target)
    );
    let (status, body) = read_body(agent(proxy_of(cfg)).get(&url).call())?;
    if status != 200 {
        return Err(http_error(status, &body));
    }
    let value: Value = serde_json::from_str(&body).map_err(|_| format!("Bad response: {body}"))?;
    let translated = value["responseData"]["translatedText"]
        .as_str()
        .unwrap_or("");
    let detail = value["responseDetails"].as_str().unwrap_or("");
    if translated.is_empty() || translated.to_uppercase().contains("MYMEMORY WARNING") {
        return Err(if detail.is_empty() {
            format!("No translation returned\n{body}")
        } else {
            detail.to_string()
        });
    }
    Ok(translated.trim().to_string())
}

fn google_translate(text: &str, from: &str, to: &str, cfg: &Config) -> Result<String, String> {
    let base = cfg.google_url.trim_end_matches('/');
    let url = format!(
        "{base}/translate_a/single?client=gtx&sl={}&tl={}&hl={}&ie=UTF-8&oe=UTF-8&otf=1&ssel=0&tsel=0&kc=7&dt=t&q={}",
        urlencoding::encode(&lang::google_code(from)),
        urlencoding::encode(&lang::google_code(to)),
        urlencoding::encode(&lang::google_code(to)),
        urlencoding::encode(text)
    );
    let response = agent(proxy_of(cfg))
        .get(&url)
        .set(
            "User-Agent",
            "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0 Safari/537.36",
        )
        .call();
    let (status, body) = read_body(response)?;
    if status != 200 {
        return Err(http_error(status, &body));
    }
    let value: Value = serde_json::from_str(&body)
        .map_err(|_| format!("The service answered with a web page, not a translation.\n{body}"))?;
    let mut out = String::new();
    if let Some(rows) = value.get(0).and_then(|v| v.as_array()) {
        for row in rows {
            if let Some(piece) = row.get(0).and_then(|v| v.as_str()) {
                out.push_str(piece);
            }
        }
    }
    if out.trim().is_empty() {
        Err(format!("No translation returned\n{body}"))
    } else {
        Ok(out.trim().to_string())
    }
}

fn bing_translate(text: &str, from: &str, to: &str, cfg: &Config) -> Result<String, String> {
    let ag = agent(proxy_of(cfg));
    let ua = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/113.0.0.0 Safari/537.36 Edg/113.0.1774.42";
    let (status, token) = read_body(
        ag.get("https://edge.microsoft.com/translate/auth")
            .set("User-Agent", ua)
            .call(),
    )?;
    if status != 200 || token.trim().is_empty() {
        return Err("Get Token Failed".into());
    }
    let url = format!(
        "https://api-edge.cognitive.microsofttranslator.com/translate?from={}&to={}&api-version=3.0&includeSentenceLength=true",
        urlencoding::encode(&lang::google_code(from)),
        urlencoding::encode(&lang::google_code(to))
    );
    let body = json!({ "type": "Json", "payload": [{ "Text": text }] }).to_string();
    let response = ag
        .post(&url)
        .set("User-Agent", ua)
        .set("accept", "*/*")
        .set("content-type", "application/json")
        .set("authorization", &format!("Bearer {}", token.trim()))
        .send_string(&body);
    let (status, body) = read_body(response)?;
    if status != 200 {
        return Err(http_error(status, &body));
    }
    let value: Value = serde_json::from_str(&body).map_err(|_| format!("Bad response: {body}"))?;
    value
        .get(0)
        .and_then(|v| v.get("translations"))
        .and_then(|v| v.get(0))
        .and_then(|v| v.get("text"))
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .ok_or_else(|| format!("No translation returned\n{body}"))
}

// ---------------------------------------------------------------------------
// Offline dictionary
// ---------------------------------------------------------------------------

const EN_ZH_PHRASES: &[(&str, &str)] = &[
    ("hello world", "你好，世界"),
    ("hello, world", "你好，世界"),
    ("hello world!", "你好，世界！"),
    ("good morning", "早上好"),
    ("good afternoon", "下午好"),
    ("good evening", "晚上好"),
    ("good night", "晚安"),
    ("thank you", "谢谢"),
    ("thanks", "谢谢"),
    ("you are welcome", "不客气"),
    ("how are you", "你好吗"),
    ("i am fine", "我很好"),
    ("i love you", "我爱你"),
    ("see you", "再见"),
    ("goodbye", "再见"),
    ("what is your name", "你叫什么名字"),
    ("my name is", "我的名字是"),
    ("nice to meet you", "很高兴认识你"),
    ("where is the station", "车站在哪里"),
    ("how much is it", "这个多少钱"),
    ("how much", "多少钱"),
    ("i do not understand", "我不明白"),
    ("do you speak english", "你会说英语吗"),
    ("please help me", "请帮助我"),
    ("what time is it", "现在几点"),
    ("have a nice day", "祝你今天愉快"),
    ("happy birthday", "生日快乐"),
    ("merry christmas", "圣诞快乐"),
    ("good luck", "祝你好运"),
];

const EN_ZH_WORDS: &[(&str, &str)] = &[
    ("hello", "你好"),
    ("world", "世界"),
    ("hi", "嗨"),
    ("yes", "是的"),
    ("no", "不"),
    ("please", "请"),
    ("sorry", "对不起"),
    ("welcome", "欢迎"),
    ("good", "好"),
    ("bad", "坏"),
    ("big", "大"),
    ("small", "小"),
    ("fast", "快"),
    ("slow", "慢"),
    ("hot", "热"),
    ("cold", "冷"),
    ("new", "新"),
    ("old", "旧"),
    ("open", "打开"),
    ("close", "关闭"),
    ("start", "开始"),
    ("stop", "停止"),
    ("read", "阅读"),
    ("write", "写作"),
    ("speak", "说"),
    ("listen", "听"),
    ("run", "跑"),
    ("walk", "走"),
    ("eat", "吃"),
    ("drink", "喝"),
    ("sleep", "睡觉"),
    ("work", "工作"),
    ("study", "学习"),
    ("music", "音乐"),
    ("movie", "电影"),
    ("sky", "天空"),
    ("sun", "太阳"),
    ("moon", "月亮"),
    ("star", "星星"),
    ("sea", "大海"),
    ("mountain", "山"),
    ("river", "河"),
    ("city", "城市"),
    ("country", "国家"),
    ("people", "人们"),
    ("home", "家"),
    ("school", "学校"),
    ("company", "公司"),
    ("money", "钱"),
    ("price", "价格"),
    ("question", "问题"),
    ("answer", "答案"),
    ("name", "名字"),
    ("color", "颜色"),
    ("number", "数字"),
    ("word", "单词"),
    ("sentence", "句子"),
    ("text", "文本"),
    ("image", "图片"),
    ("screenshot", "截图"),
    ("software", "软件"),
    ("download", "下载"),
    ("upload", "上传"),
    ("error", "错误"),
    ("success", "成功"),
    ("time", "时间"),
    ("day", "白天"),
    ("night", "夜晚"),
    ("today", "今天"),
    ("tomorrow", "明天"),
    ("yesterday", "昨天"),
    ("one", "一"),
    ("two", "二"),
    ("three", "三"),
    ("red", "红色"),
    ("blue", "蓝色"),
    ("green", "绿色"),
    ("water", "水"),
    ("food", "食物"),
    ("cat", "猫"),
    ("dog", "狗"),
    ("book", "书"),
    ("computer", "电脑"),
    ("translation", "翻译"),
    ("language", "语言"),
    ("peace", "和平"),
    ("love", "爱"),
    ("friend", "朋友"),
    ("house", "房子"),
    ("car", "汽车"),
    ("road", "道路"),
    ("light", "光"),
    ("dark", "黑暗"),
];

fn local_translate(text: &str, from: &str, to: &str, detected: &str) -> Result<String, String> {
    let from = if from == "auto" { detected } else { from };
    let en_zh = matches!(from, "en") && matches!(to, "zh_cn" | "zh_tw");
    let zh_en = matches!(from, "zh_cn" | "zh_tw") && from != to && matches!(to, "en");
    if !en_zh && !zh_en {
        return Err("Local Dictionary supports English ⇄ Chinese only.\nPick MyMemory or Google for other languages.".into());
    }

    if en_zh {
        let words: Vec<String> = text
            .split_whitespace()
            .map(|w| {
                w.trim_matches(|c: char| c.is_ascii_punctuation())
                    .to_lowercase()
            })
            .filter(|w| !w.is_empty())
            .collect();
        let mut out = String::new();
        let mut hits = 0;
        let mut i = 0;
        while i < words.len() {
            let mut matched = false;
            for len in (1..=3).rev() {
                if i + len <= words.len() {
                    let candidate = words[i..i + len].join(" ");
                    if let Some((_, v)) = EN_ZH_PHRASES.iter().find(|(k, _)| *k == candidate) {
                        out.push_str(v);
                        hits += 1;
                        i += len;
                        matched = true;
                        break;
                    }
                }
            }
            if matched {
                continue;
            }
            let word = &words[i];
            if let Some((_, v)) = EN_ZH_WORDS.iter().find(|(k, _)| *k == word) {
                out.push_str(v);
                hits += 1;
            } else {
                out.push_str(word);
            }
            i += 1;
        }
        if hits == 0 {
            return Err(format!(
                "Local Dictionary has no entry for “{}”.\nIt holds {} common words and phrases.",
                text.trim(),
                EN_ZH_WORDS.len() + EN_ZH_PHRASES.len()
            ));
        }
        Ok(out)
    } else {
        let mut out: Vec<String> = Vec::new();
        let mut hits = 0;
        let mut buffer = String::new();
        let flush = |buffer: &mut String, out: &mut Vec<String>, hits: &mut i32| {
            if buffer.is_empty() {
                return;
            }
            let word = buffer.clone();
            buffer.clear();
            if let Some((_, v)) = EN_ZH_WORDS.iter().find(|(_, z)| *z == word) {
                out.push((*v).to_string());
                *hits += 1;
            } else {
                out.push(word);
            }
        };
        for c in text.chars() {
            if c.is_whitespace() || c.is_ascii_punctuation() || "，。！？、；：".contains(c)
            {
                flush(&mut buffer, &mut out, &mut hits);
                if "，。！？、；：".contains(c) {
                    out.push(c.to_string());
                }
            } else {
                buffer.push(c);
            }
        }
        flush(&mut buffer, &mut out, &mut hits);
        if hits == 0 {
            return Err(format!(
                "Local Dictionary has no entry for “{}”.\nIt holds {} common words and phrases.",
                text.trim(),
                EN_ZH_WORDS.len() + EN_ZH_PHRASES.len()
            ));
        }
        Ok(out.join(" "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_phrase() {
        assert_eq!(
            local_translate("Hello World", "en", "zh_cn", "en").unwrap(),
            "你好，世界"
        );
    }

    #[test]
    fn local_word_by_word() {
        assert!(
            local_translate("good morning friend", "en", "zh_cn", "en")
                .unwrap()
                .contains("早上好")
        );
    }

    #[test]
    fn local_single_word_phrase() {
        assert_eq!(
            local_translate("thanks", "en", "zh_cn", "en").unwrap(),
            "谢谢"
        );
    }
}
