//! RI-04：可版本化 AnalyzerProfile 适配器。
//!
//! `jieba_v1` 是默认 profile，token 流与旧 `SousouJiebaTokenizer` 完全一致；
//! `multilingual_v1` 是纯 Rust 实验 profile（NFKD/去变音符 + Unicode 字母数字词切分 +
//! CJK unigram/bigram 双路），不引入 ICU 原生依赖；是否切换默认必须经固定回归集评测。
//! 非默认 profile 使用独立派生目录与独立 DocMapping 版本，避免污染默认索引。

use sousou_algo::{normalize_cjk, GLOBAL_JIEBA};
use sousou_core::{
    AnalyzerProfileSpec, ANALYZER_PROFILE_JIEBA_V1, ANALYZER_PROFILE_MULTILINGUAL_V1,
};
use std::sync::Arc;
use tantivy::tokenizer::{Token, TokenStream, Tokenizer};
use unicode_normalization::char::is_combining_mark;
use unicode_normalization::UnicodeNormalization;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnalyzedToken {
    pub text: String,
    /// 归一化文本内的字节偏移（默认 profile 保留旧占位；实验 profile 记录归一化文本偏移）。
    pub offset_from: usize,
    pub offset_to: usize,
    pub position: usize,
}

pub trait AnalyzerAdapter: Send + Sync {
    fn spec(&self) -> &AnalyzerProfileSpec;
    fn tokenize(&self, text: &str) -> Vec<AnalyzedToken>;
}

#[derive(Debug, Clone)]
pub struct JiebaV1Analyzer {
    spec: AnalyzerProfileSpec,
}

impl JiebaV1Analyzer {
    pub fn new() -> Self {
        Self {
            spec: AnalyzerProfileSpec::jieba_v1(),
        }
    }
}

impl Default for JiebaV1Analyzer {
    fn default() -> Self {
        Self::new()
    }
}

impl AnalyzerAdapter for JiebaV1Analyzer {
    fn spec(&self) -> &AnalyzerProfileSpec {
        &self.spec
    }

    fn tokenize(&self, text: &str) -> Vec<AnalyzedToken> {
        tokenize_jieba_v1(text)
    }
}

#[derive(Debug, Clone)]
pub struct MultilingualV1Analyzer {
    spec: AnalyzerProfileSpec,
}

impl MultilingualV1Analyzer {
    pub fn new() -> Self {
        Self {
            spec: AnalyzerProfileSpec::multilingual_v1(),
        }
    }
}

impl Default for MultilingualV1Analyzer {
    fn default() -> Self {
        Self::new()
    }
}

impl AnalyzerAdapter for MultilingualV1Analyzer {
    fn spec(&self) -> &AnalyzerProfileSpec {
        &self.spec
    }

    fn tokenize(&self, text: &str) -> Vec<AnalyzedToken> {
        tokenize_multilingual_v1(text)
    }
}

/// 编译期 profile 注册表入口：未知 id 回退默认 `jieba_v1`（不静默启用实验行为）。
pub fn analyzer_for(spec: &AnalyzerProfileSpec) -> Arc<dyn AnalyzerAdapter> {
    match spec.id.as_str() {
        ANALYZER_PROFILE_MULTILINGUAL_V1 => Arc::new(MultilingualV1Analyzer::new()),
        ANALYZER_PROFILE_JIEBA_V1 => Arc::new(JiebaV1Analyzer::new()),
        _ => Arc::new(JiebaV1Analyzer::new()),
    }
}

/// 默认 profile：与旧 `SousouJiebaTokenizer` 逐 token 等价（默认基线不可变）。
pub fn tokenize_jieba_v1(text: &str) -> Vec<AnalyzedToken> {
    let normalized = normalize_cjk(text);
    let words = GLOBAL_JIEBA.cut_for_search(&normalized, true);
    let mut tokens = Vec::with_capacity(words.len());
    let mut pos = 0usize;
    for w in words {
        let trimmed = w.word.trim();
        if trimmed.is_empty()
            || trimmed
                .chars()
                .all(|c| c.is_whitespace() || c.is_ascii_punctuation())
        {
            continue;
        }
        tokens.push(AnalyzedToken {
            text: trimmed.to_string(),
            offset_from: 0,
            offset_to: trimmed.len(),
            position: pos,
        });
        pos += 1;
    }
    tokens
}

/// 实验 profile：NFKD + 去组合变音符 + 小写 + 繁简归一；CJK 走 unigram+bigram 双路，
/// 其他脚本按 Unicode 字母/数字连续段切词，并保留归一化文本中的字节偏移。
pub fn tokenize_multilingual_v1(text: &str) -> Vec<AnalyzedToken> {
    let decomposed: String = text.nfkd().collect();
    let folded: String = decomposed
        .chars()
        .filter(|c| !is_combining_mark(*c))
        .flat_map(|c| c.to_lowercase())
        .collect();
    let normalized = normalize_cjk(&folded);
    let chars: Vec<(usize, char)> = normalized.char_indices().collect();
    let mut tokens = Vec::new();
    let mut i = 0usize;
    let mut pos = 0usize;
    while i < chars.len() {
        let ch = chars[i].1;
        if is_cjk_char(ch) {
            let start = i;
            let mut end = i + 1;
            while end < chars.len() && is_cjk_char(chars[end].1) {
                end += 1;
            }
            for k in start..end {
                let (from, c) = chars[k];
                let to = chars.get(k + 1).map(|(off, _)| *off).unwrap_or(normalized.len());
                tokens.push(AnalyzedToken {
                    text: c.to_string(),
                    offset_from: from,
                    offset_to: to,
                    position: pos,
                });
                if k + 1 < end {
                    let next = chars[k + 1].1;
                    let pair_to = chars
                        .get(k + 2)
                        .map(|(off, _)| *off)
                        .unwrap_or(normalized.len());
                    tokens.push(AnalyzedToken {
                        text: format!("{c}{next}"),
                        offset_from: from,
                        offset_to: pair_to,
                        position: pos,
                    });
                }
                pos += 1;
            }
            i = end;
        } else if ch.is_alphanumeric() || ch == '_' {
            let start = i;
            let mut end = i + 1;
            while end < chars.len() {
                let c = chars[end].1;
                if is_cjk_char(c) || !(c.is_alphanumeric() || c == '_') {
                    break;
                }
                end += 1;
            }
            let to = chars
                .get(end)
                .map(|(off, _)| *off)
                .unwrap_or(normalized.len());
            let word: String = chars[start..end].iter().map(|(_, c)| *c).collect();
            if !word.is_empty() {
                tokens.push(AnalyzedToken {
                    text: word,
                    offset_from: chars[start].0,
                    offset_to: to,
                    position: pos,
                });
                pos += 1;
            }
            i = end;
        } else {
            i += 1;
        }
    }
    tokens
}

pub fn tokenize_with_profile(profile: &AnalyzerProfileSpec, text: &str) -> Vec<AnalyzedToken> {
    match profile.id.as_str() {
        ANALYZER_PROFILE_MULTILINGUAL_V1 => tokenize_multilingual_v1(text),
        _ => tokenize_jieba_v1(text),
    }
}

fn is_cjk_char(ch: char) -> bool {
    let cp = ch as u32;
    (0x3400..=0x4DBF).contains(&cp)
        || (0x4E00..=0x9FFF).contains(&cp)
        || (0x3040..=0x30FF).contains(&cp)
        || (0xAC00..=0xD7AF).contains(&cp)
        || (0xF900..=0xFAFF).contains(&cp)
}

pub struct VecTokenStream {
    tokens: Vec<Token>,
    index: usize,
}

impl TokenStream for VecTokenStream {
    fn advance(&mut self) -> bool {
        if self.index < self.tokens.len() {
            self.index += 1;
            true
        } else {
            false
        }
    }

    fn token(&self) -> &Token {
        &self.tokens[self.index - 1]
    }

    fn token_mut(&mut self) -> &mut Token {
        &mut self.tokens[self.index - 1]
    }
}

/// Tantivy 适配器：同一 TokenStream 实现承载不同 AnalyzerProfile。
#[derive(Clone)]
pub struct TantivyAnalyzer {
    spec: AnalyzerProfileSpec,
}

impl TantivyAnalyzer {
    pub fn new(spec: AnalyzerProfileSpec) -> Self {
        Self { spec }
    }
}

impl Tokenizer for TantivyAnalyzer {
    type TokenStream<'a> = VecTokenStream;

    fn token_stream<'a>(&'a mut self, text: &'a str) -> Self::TokenStream<'a> {
        let tokens = tokenize_with_profile(&self.spec, text)
            .into_iter()
            .map(|t| Token {
                offset_from: t.offset_from,
                offset_to: t.offset_to,
                position: t.position,
                text: t.text,
                position_length: 1,
            })
            .collect();
        VecTokenStream { tokens, index: 0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_profile_keeps_legacy_jieba_token_stream() {
        let tokens = tokenize_jieba_v1("人工智能 SSNI-888");
        let texts: Vec<&str> = tokens.iter().map(|t| t.text.as_str()).collect();
        assert!(texts.contains(&"人工智能") || texts.contains(&"人工"), "{texts:?}");
        assert!(texts.iter().any(|t| t.to_ascii_uppercase().contains("SSNI")), "{texts:?}");
    }

    #[test]
    fn multilingual_profile_folds_diacritics_and_emits_cjk_unigram_bigram() {
        let tokens = tokenize_multilingual_v1("Café 人工智能 Привет");
        let texts: Vec<&str> = tokens.iter().map(|t| t.text.as_str()).collect();
        assert!(texts.contains(&"cafe"), "diacritics folded: {texts:?}");
        assert!(texts.contains(&"人工"), "bigram present: {texts:?}");
        assert!(texts.contains(&"工智"), "bigram present: {texts:?}");
        assert!(texts.contains(&"智"), "unigram present: {texts:?}");
        assert!(texts.contains(&"привет"), "cyrillic lowercased: {texts:?}");
    }

    #[test]
    fn profile_fallback_is_explicit_and_default_is_unchanged() {
        let (spec, fell_back) = resolve_or_fallback("not_a_profile");
        assert!(fell_back);
        assert_eq!(spec.id, ANALYZER_PROFILE_JIEBA_V1);
        assert_eq!(spec.mapping_version, 5);
        let multi = AnalyzerProfileSpec::multilingual_v1();
        assert_eq!(multi.mapping_version, 6);
        assert!(multi.effective_index_dir("/data/index").ends_with(".analyzer-multilingual_v1"));
    }

    fn resolve_or_fallback(raw: &str) -> (AnalyzerProfileSpec, bool) {
        sousou_core::resolve_analyzer_profile(Some(raw))
    }
}