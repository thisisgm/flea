#[derive(Default)]
pub(super) struct Comments {
    english: Option<Box<str>>,
    // Packed as repeated [lang_len: u16 LE][val_len: u16 LE][lang bytes][raw XML value bytes]
    // in one tight allocation so unused locales cost no per-entry heap allocations or entity decoding.
    translated: Box<[u8]>,
}

impl Comments {
    // Sample input: <comment xml:lang="ja">PNG 画像</comment><comment>PNG image</comment>.
    pub(super) fn parse(mut text: &str) -> Self {
        let mut english: Option<Box<str>> = None;
        let mut packed: Vec<u8> = Vec::new();
        while let Some(start) = text.find("<comment") {
            text = &text[start + "<comment".len()..];
            let Some(end) = text.find('>') else { break };
            let tag = &text[..end];
            text = &text[end + 1..];
            if !tag.is_empty() && !tag.starts_with(char::is_whitespace) {
                continue;
            }
            if tag.trim_end().ends_with('/') {
                continue;
            }
            let Some(close) = text.find("</comment>") else {
                break;
            };
            let value = &text[..close];
            if let Some(language) = language(tag) {
                if !value.trim().is_empty()
                    && let (Ok(lang_len), Ok(val_len)) =
                        (u16::try_from(language.len()), u16::try_from(value.len()))
                {
                    packed.extend_from_slice(&lang_len.to_le_bytes());
                    packed.extend_from_slice(&val_len.to_le_bytes());
                    for byte in language.bytes() {
                        packed.push(if byte == b'_' { b'-' } else { byte });
                    }
                    packed.extend_from_slice(value.as_bytes());
                }
            } else if !tag.contains("xml:lang") && english.is_none() {
                english = Some(value.into());
            }
            text = &text[close + "</comment>".len()..];
        }
        Self {
            english,
            translated: packed.into_boxed_slice(),
        }
    }

    pub(super) fn select(&self, code: &str) -> Option<String> {
        if code == "en" {
            return self.english.as_deref().map(str::to_string);
        }
        self.translation(code)
            .or_else(|| self.english.as_deref().map(str::to_string))
    }

    pub(super) fn translation(&self, code: &str) -> Option<String> {
        if self.translated.is_empty() {
            return None;
        }
        let code = code.replace('_', "-");
        let tag = match code.as_str() {
            "zh-CN" => "zh-Hans-CN",
            "zh-TW" => "zh-Hant-TW",
            "sr" => "sr-Cyrl",
            "no" => "nb",
            _ => &code,
        };
        let base = code.split_once('-').map(|(base, _)| base);
        let (mut exact, mut alias, mut base_hit) = (None, None, None);
        let mut cursor = self.translated.as_ref();
        while cursor.len() >= 4 {
            let lang_len = u16::from_le_bytes([cursor[0], cursor[1]]) as usize;
            let val_len = u16::from_le_bytes([cursor[2], cursor[3]]) as usize;
            let Some(rest) = cursor.get(4..) else { break };
            let Some(total) = lang_len.checked_add(val_len) else {
                break;
            };
            if rest.len() < total {
                break;
            }
            if let (Ok(lang), Ok(raw)) = (
                std::str::from_utf8(&rest[..lang_len]),
                std::str::from_utf8(&rest[lang_len..total]),
            ) {
                if exact.is_none() && lang == code {
                    exact = Some(raw);
                    break;
                }
                if alias.is_none() && lang == tag {
                    alias = Some(raw);
                }
                if base_hit.is_none() && base == Some(lang) {
                    base_hit = Some(raw);
                }
            }
            cursor = &rest[total..];
        }
        exact.or(alias).or(base_hit).map(decode)
    }
}

// Sample input: xml:lang="pt-BR" names the comment's locale.
fn language(tag: &str) -> Option<&str> {
    let (_, rest) = tag.split_once("xml:lang")?;
    let value = rest.trim_start().strip_prefix('=')?.trim_start();
    let quote = value.chars().next().filter(|c| matches!(c, '\'' | '"'))?;
    value[1..].split_once(quote).map(|(language, _)| language)
}

// Sample input: "image &amp; drawing" becomes "image & drawing".
fn decode(mut text: &str) -> String {
    let mut result = String::new();
    while let Some(start) = text.find('&') {
        result.push_str(&text[..start]);
        text = &text[start..];
        let Some(end) = text.find(';') else { break };
        let entity = &text[1..end];
        let character = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => entity
                .strip_prefix("#x")
                .and_then(|n| u32::from_str_radix(n, 16).ok())
                .or_else(|| entity.strip_prefix('#').and_then(|n| n.parse().ok()))
                .and_then(char::from_u32),
        };
        match character {
            Some(c) => result.push(c),
            None => result.push_str(&text[..=end]),
        }
        text = &text[end + 1..];
    }
    result.push_str(text);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kind_lang_comments_select_exact_then_base_then_english() {
        let comments = Comments::parse(concat!(
            "<comment xml:lang='fr'>image &amp; dessin</comment>",
            "<comment xml:lang='pt'>imagem</comment><comment xml:lang='pt-BR'>imagem BR</comment>",
            "<comment xml:lang='zh-Hant-TW'>PNG &#x5716;&#20687;</comment>",
            "<comment xml:lang='zh-Hans-CN'>PNG 图像</comment>",
            "<comment xml:lang='sr-Cyrl'>ПНГ слика</comment><comment>PNG &amp; image</comment>",
        ));
        for (code, expected) in [
            ("fr", "image & dessin"),
            ("pt-BR", "imagem BR"),
            ("pt_BR", "imagem BR"),
            ("pt-PT", "imagem"),
            ("zh-TW", "PNG 圖像"),
            ("zh-CN", "PNG 图像"),
            ("sr", "ПНГ слика"),
            ("en", "PNG &amp; image"),
            ("fil", "PNG &amp; image"),
        ] {
            assert_eq!(comments.select(code).as_deref(), Some(expected), "{code}");
        }
    }

    #[test]
    fn kind_lang_empty_missing_and_unrelated_comments_do_not_replace_english() {
        let comments = Comments::parse("<commentary>wrong</commentary><comment xml:lang='ja'> </comment><comment>Data</comment>");
        assert_eq!(comments.select("ja").as_deref(), Some("Data"));
        assert_eq!(Comments::parse("").select("ja"), None);
        assert_eq!(
            Comments::parse("<comment xml:lang='ja'>画像</comment>").select("en"),
            None
        );
    }

    #[test]
    fn kind_lang_self_closing_translation_keeps_untranslated_fallback() {
        let comments = Comments::parse("<comment xml:lang='ja'/><comment>PNG image</comment>");
        assert_eq!(comments.select("en").as_deref(), Some("PNG image"));
        assert_eq!(comments.select("ja").as_deref(), Some("PNG image"));
    }

    #[test]
    fn kind_lang_duplicate_entries_keep_first_occurrence_per_precedence() {
        let comments = Comments::parse(concat!(
            "<comment xml:lang='pt'>first-base</comment>",
            "<comment xml:lang='pt'>second-base</comment>",
            "<comment xml:lang='pt_BR'>first-exact</comment>",
            "<comment xml:lang='pt-BR'>second-exact</comment>",
        ));
        assert_eq!(comments.select("pt-BR").as_deref(), Some("first-exact"));
        assert_eq!(comments.select("pt-PT").as_deref(), Some("first-base"));
    }
}
