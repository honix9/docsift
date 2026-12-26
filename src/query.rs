//! Boolean and phrase query lexer, parser, and FTS5 compiler.

use std::fmt;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::tokenizer::tokenize;

/// Parsed inline search operators extracted from a raw query string, such as
/// `ext:pdf`, `path:财务`, `name:cwbb`, `size:>1mb`, `mtime:7d`, and `regex:HT-\d+` / `/pattern/`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InlineModifiers {
    /// Remaining query text after stripping recognized inline modifiers.
    pub residual_query: String,
    /// Exact extension filter(s) from `ext:pdf` or `ext:docx,ofd` (lowercased with leading dot).
    pub exts: Vec<String>,
    /// Path substring filter from `path:...` or `in:...`.
    pub path_contains: Option<String>,
    /// Minimum size in bytes from `size:>10kb` / `size:>=1mb`.
    pub min_size: Option<u64>,
    /// Maximum size in bytes from `size:<5mb` / `size:<=500kb`.
    pub max_size: Option<u64>,
    /// Minimum mtime unix seconds from `mtime:7d` / `mtime:30d` / `mtime:YYYY-MM-DD`.
    pub min_mtime: Option<i64>,
    /// Force filename-only search from `name:...`.
    pub name_only: bool,
    /// Regex pattern from `regex:...` or `/pattern/`.
    pub regex_pattern: Option<String>,
}

fn parse_size_bytes(raw: &str) -> Option<u64> {
    let low = raw.trim().to_ascii_lowercase();
    let (num_str, mult): (&str, u64) = if let Some(s) = low.strip_suffix("gb") {
        (s, 1024 * 1024 * 1024)
    } else if let Some(s) = low.strip_suffix("mb") {
        (s, 1024 * 1024)
    } else if let Some(s) = low.strip_suffix("kb") {
        (s, 1024)
    } else if let Some(s) = low.strip_suffix('g') {
        (s, 1024 * 1024 * 1024)
    } else if let Some(s) = low.strip_suffix('m') {
        (s, 1024 * 1024)
    } else if let Some(s) = low.strip_suffix('k') {
        (s, 1024)
    } else if let Some(s) = low.strip_suffix('b') {
        (s, 1)
    } else {
        (low.as_str(), 1)
    };
    let val: f64 = num_str.trim().parse().ok()?;
    if val.is_sign_negative() || !val.is_finite() {
        return None;
    }
    Some((val * mult as f64) as u64)
}

fn parse_mtime_cutoff(raw: &str) -> Option<i64> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let low = raw.trim().to_ascii_lowercase();
    if let Some(days) = low.strip_suffix('d').and_then(|s| s.parse::<i64>().ok()) {
        return Some(now - days.saturating_mul(86_400));
    }
    if let Some(hours) = low.strip_suffix('h').and_then(|s| s.parse::<i64>().ok()) {
        return Some(now - hours.saturating_mul(3_600));
    }
    if let Some(weeks) = low.strip_suffix('w').and_then(|s| s.parse::<i64>().ok()) {
        return Some(now - weeks.saturating_mul(7 * 86_400));
    }
    // Parse YYYY-MM-DD using civil-date to Unix epoch formula.
    let parts: Vec<&str> = low.split('-').collect();
    if parts.len() == 3 {
        let y: i64 = parts[0].parse().ok()?;
        let m: i64 = parts[1].parse().ok()?;
        let d: i64 = parts[2].parse().ok()?;
        if (1970..=2100).contains(&y) && (1..=12).contains(&m) && (1..=31).contains(&d) {
            let y_adj = if m <= 2 { y - 1 } else { y };
            let era = if y_adj >= 0 { y_adj } else { y_adj - 399 } / 400;
            let yoe = y_adj - era * 400;
            let m_adj = if m > 2 { m - 3 } else { m + 9 };
            let doy = (153 * m_adj + 2) / 5 + d - 1;
            let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
            let days_since_epoch = era * 146_097 + doe - 719_468;
            return Some(days_since_epoch * 86_400);
        }
    }
    None
}

/// Extracts recognized inline modifiers (`ext:`, `path:`/`in:`, `name:`, `size:`, `mtime:`,
/// `regex:`, `/pattern/`) from `input` while leaving quoted phrases and standard boolean terms intact.
pub fn extract_inline_modifiers(input: &str) -> InlineModifiers {
    let mut mods = InlineModifiers::default();
    let mut residual = Vec::new();

    // Split on whitespace while keeping quoted strings and `/.../` regex literals intact.
    let mut chunks: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut in_slash = false;
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        let ch = chars[i];
        if in_quotes {
            cur.push(ch);
            if ch == '"' {
                in_quotes = false;
            }
            i += 1;
            continue;
        }
        if in_slash {
            cur.push(ch);
            if ch == '\\' && i + 1 < chars.len() {
                i += 1;
                cur.push(chars[i]);
            } else if ch == '/' {
                in_slash = false;
            }
            i += 1;
            continue;
        }
        if ch.is_whitespace() {
            if !cur.is_empty() {
                chunks.push(std::mem::take(&mut cur));
            }
            i += 1;
            continue;
        }
        if ch == '"' {
            in_quotes = true;
            cur.push(ch);
            i += 1;
            continue;
        }
        if ch == '/' && cur.is_empty() {
            in_slash = true;
            cur.push(ch);
            i += 1;
            continue;
        }
        cur.push(ch);
        i += 1;
    }
    if !cur.is_empty() {
        chunks.push(cur);
    }

    for token in chunks {
        // Shorthand regex literal: /pattern/
        if token.len() >= 3 && token.starts_with('/') && token.ends_with('/') {
            mods.regex_pattern = Some(token[1..token.len() - 1].to_string());
            continue;
        }

        if let Some((prefix, val)) = token.split_once(':') {
            let key = prefix.to_ascii_lowercase();
            let val_clean = val.trim_matches('"');
            match key.as_str() {
                "ext" | "type" if !val_clean.is_empty() => {
                    for part in val_clean.split(',') {
                        let p = part.trim().trim_start_matches('.').to_ascii_lowercase();
                        if !p.is_empty() {
                            let dotted = format!(".{p}");
                            if !mods.exts.contains(&dotted) {
                                mods.exts.push(dotted);
                            }
                        }
                    }
                    continue;
                }
                "path" | "in" | "dir" if !val_clean.is_empty() => {
                    mods.path_contains = Some(val_clean.to_string());
                    continue;
                }
                "name" | "file" if !val_clean.is_empty() => {
                    mods.name_only = true;
                    residual.push(val.to_string());
                    continue;
                }
                "size" if !val_clean.is_empty() => {
                    if let Some(rest) = val_clean
                        .strip_prefix(">=")
                        .or_else(|| val_clean.strip_prefix('>'))
                    {
                        if let Some(bytes) = parse_size_bytes(rest) {
                            mods.min_size = Some(bytes);
                            continue;
                        }
                    } else if let Some(rest) = val_clean
                        .strip_prefix("<=")
                        .or_else(|| val_clean.strip_prefix('<'))
                    {
                        if let Some(bytes) = parse_size_bytes(rest) {
                            mods.max_size = Some(bytes);
                            continue;
                        }
                    }
                }
                "mtime" | "days" | "since" if !val_clean.is_empty() => {
                    if let Some(cutoff) = parse_mtime_cutoff(val_clean) {
                        mods.min_mtime = Some(cutoff);
                        continue;
                    }
                }
                "regex" | "re" if !val_clean.is_empty() => {
                    mods.regex_pattern = Some(val_clean.to_string());
                    continue;
                }
                _ => {}
            }
        }
        residual.push(token);
    }

    mods.residual_query = residual.join(" ");
    mods
}

/// Error returned when a user query has invalid syntax or unsupported negation placement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueryError {
    /// Human-readable syntax or semantic error message.
    pub message: String,
    /// 1-based character offset in the input query where the error occurred.
    pub position: usize,
}

impl QueryError {
    /// Constructs a `QueryError` at the given 1-based character position.
    pub fn new(message: impl Into<String>, position: usize) -> Self {
        Self {
            message: message.into(),
            position,
        }
    }
}

impl fmt::Display for QueryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} (position {})", self.message, self.position)
    }
}

impl std::error::Error for QueryError {}

/// Compiled execution plan ready for SQLite FTS5 query binding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompiledQuery {
    /// Positive FTS5 `MATCH` expression, or `None` for pure-negation queries like `!beta`.
    pub positive: Option<String>,
    /// Exclusion FTS5 `MATCH` expressions applied via `rowid NOT IN (...)`.
    pub negatives: Vec<String>,
    /// Positive query terms used to locate context snippets.
    pub highlight_terms: Vec<String>,
}

/// Parsed abstract syntax tree node for boolean/phrase queries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AstNode {
    /// Single term or quoted phrase.
    Term {
        /// Raw term or phrase text.
        text: String,
        /// 1-based character position in the original query.
        pos: usize,
    },
    /// Logical conjunction (`&` or implicit adjacency).
    And(Box<AstNode>, Box<AstNode>),
    /// Logical disjunction (`|`).
    Or(Box<AstNode>, Box<AstNode>),
    /// Logical negation (`!`).
    Not {
        /// Negated child expression.
        child: Box<AstNode>,
        /// 1-based character position of the `!` operator.
        pos: usize,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum LexKind {
    LParen,
    RParen,
    And,
    Or,
    Not,
    Term(String),
}

#[derive(Debug, Clone)]
struct LexToken {
    kind: LexKind,
    pos: usize,
}

fn lex(input: &str) -> Result<Vec<LexToken>, QueryError> {
    let chars: Vec<char> = input.chars().collect();
    let n = chars.len();
    let mut i = 0;
    let mut out = Vec::new();

    while i < n {
        let ch = chars[i];
        if ch.is_whitespace() {
            i += 1;
            continue;
        }
        let pos = i + 1;
        match ch {
            '(' => {
                out.push(LexToken {
                    kind: LexKind::LParen,
                    pos,
                });
                i += 1;
            }
            ')' => {
                out.push(LexToken {
                    kind: LexKind::RParen,
                    pos,
                });
                i += 1;
            }
            '&' => {
                out.push(LexToken {
                    kind: LexKind::And,
                    pos,
                });
                i += 1;
            }
            '|' => {
                out.push(LexToken {
                    kind: LexKind::Or,
                    pos,
                });
                i += 1;
            }
            '!' => {
                out.push(LexToken {
                    kind: LexKind::Not,
                    pos,
                });
                i += 1;
            }
            '"' => {
                i += 1;
                let mut buf = String::new();
                let mut closed = false;
                while i < n {
                    if chars[i] == '\\' && i + 1 < n && chars[i + 1] == '"' {
                        buf.push('"');
                        i += 2;
                        continue;
                    }
                    if chars[i] == '"' {
                        closed = true;
                        i += 1;
                        break;
                    }
                    buf.push(chars[i]);
                    i += 1;
                }
                if !closed {
                    return Err(QueryError::new("unclosed double quote", pos));
                }
                if buf.trim().is_empty() {
                    return Err(QueryError::new("empty quoted phrase", pos));
                }
                out.push(LexToken {
                    kind: LexKind::Term(buf),
                    pos,
                });
            }
            _ => {
                let start = i;
                while i < n
                    && !chars[i].is_whitespace()
                    && !matches!(chars[i], '(' | ')' | '&' | '|' | '!' | '"')
                {
                    i += 1;
                }
                let text: String = chars[start..i].iter().collect();
                out.push(LexToken {
                    kind: LexKind::Term(text),
                    pos,
                });
            }
        }
    }

    Ok(out)
}

struct Parser {
    tokens: Vec<LexToken>,
    pos: usize,
    input_len: usize,
}

impl Parser {
    fn peek(&self) -> Option<&LexToken> {
        self.tokens.get(self.pos)
    }

    fn current_char_pos(&self) -> usize {
        self.peek()
            .map(|t| t.pos)
            .unwrap_or_else(|| self.input_len.saturating_add(1))
    }

    fn parse(mut self) -> Result<AstNode, QueryError> {
        if self.tokens.is_empty() {
            return Err(QueryError::new("empty query", 1));
        }
        let node = self.parse_or()?;
        if let Some(extra) = self.peek() {
            return Err(QueryError::new("unexpected trailing token", extra.pos));
        }
        Ok(node)
    }

    fn parse_or(&mut self) -> Result<AstNode, QueryError> {
        let mut node = self.parse_and()?;
        while matches!(self.peek().map(|t| &t.kind), Some(LexKind::Or)) {
            self.pos += 1;
            let rhs = self.parse_and()?;
            node = AstNode::Or(Box::new(node), Box::new(rhs));
        }
        Ok(node)
    }

    fn parse_and(&mut self) -> Result<AstNode, QueryError> {
        let mut node = self.parse_not()?;
        loop {
            match self.peek().map(|t| &t.kind) {
                Some(LexKind::And) => {
                    self.pos += 1;
                    let rhs = self.parse_not()?;
                    node = AstNode::And(Box::new(node), Box::new(rhs));
                }
                Some(LexKind::Term(_) | LexKind::LParen | LexKind::Not) => {
                    let rhs = self.parse_not()?;
                    node = AstNode::And(Box::new(node), Box::new(rhs));
                }
                _ => break,
            }
        }
        Ok(node)
    }

    fn parse_not(&mut self) -> Result<AstNode, QueryError> {
        if let Some(tok) = self.peek() {
            if tok.kind == LexKind::Not {
                let pos = tok.pos;
                self.pos += 1;
                let child = self.parse_not()?;
                return Ok(AstNode::Not {
                    child: Box::new(child),
                    pos,
                });
            }
        }
        self.parse_primary()
    }

    fn parse_primary(&mut self) -> Result<AstNode, QueryError> {
        let Some(tok) = self.peek().cloned() else {
            return Err(QueryError::new(
                "expected a term or '('",
                self.current_char_pos(),
            ));
        };

        match tok.kind {
            LexKind::LParen => {
                self.pos += 1;
                let inner = self.parse_or()?;
                match self.peek() {
                    Some(rp) if rp.kind == LexKind::RParen => {
                        self.pos += 1;
                        Ok(inner)
                    }
                    _ => Err(QueryError::new(
                        "missing closing ')'",
                        self.current_char_pos(),
                    )),
                }
            }
            LexKind::Term(text) => {
                self.pos += 1;
                Ok(AstNode::Term { text, pos: tok.pos })
            }
            _ => Err(QueryError::new("expected a term or '('", tok.pos)),
        }
    }
}

/// Parses a query string into an [`AstNode`] without compiling it to SQL.
pub fn parse_query(input: &str) -> Result<AstNode, QueryError> {
    let tokens = lex(input)?;
    let parser = Parser {
        tokens,
        pos: 0,
        input_len: input.chars().count(),
    };
    parser.parse()
}

fn escape_fts_token(token: &str) -> String {
    token.replace('"', "\"\"")
}

fn render_positive(node: &AstNode) -> Result<Option<String>, QueryError> {
    match node {
        AstNode::Term { text, .. } => {
            let is_prefix = text.ends_with('*') && text.len() > 1;
            let raw = if is_prefix {
                text.trim_end_matches('*')
            } else {
                text.as_str()
            };
            let toks = tokenize(raw);
            if toks.is_empty() {
                return Ok(None);
            }
            // For 3+ char CJK proper nouns whose trailing character was not merged into a 2-char
            // lexicon word (e.g. `丹东港` -> `["丹", "东", "港"]`), allow trailing FTS5 prefix
            // (`"丹 东 港*"`) so it also recalls compound continuations like `丹东港口有限公司`
            // (`["丹", "东", "港口"]`) while keeping 2-char terms (`年会` -> `"年 会"`) exact.
            let cjk_tail_prefix = !is_prefix
                && raw.chars().count() >= 3
                && raw.chars().all(crate::tokenizer::is_cjk)
                && toks.len() >= 2
                && toks.last().is_some_and(|t| t.chars().count() == 1);
            let suffix = if is_prefix || cjk_tail_prefix {
                "*"
            } else {
                ""
            };
            if toks.len() == 1 {
                let exact = format!("\"{}\"{suffix}", escape_fts_token(&toks[0]));
                // If the user typed a camelCase/PascalCase/Acronym identifier (e.g. `UserProfile`
                // or `HTTPTimeout`), match BOTH the exact compound token (100% backward-compatible
                // with pre-split DBs + boosts exact matches in BM25) AND the split phrase (recalls
                // `getUserProfile`, `HTTP_TIMEOUT_MS`, `HTTPTimeoutMs`, etc.).
                if let Some(parts) = crate::tokenizer::split_camel_identifier(raw) {
                    let joined = parts
                        .iter()
                        .map(|t| escape_fts_token(t))
                        .collect::<Vec<_>>()
                        .join(" ");
                    Ok(Some(format!("({exact} OR \"{joined}\"{suffix})")))
                } else {
                    Ok(Some(exact))
                }
            } else {
                let joined = toks
                    .iter()
                    .map(|t| escape_fts_token(t))
                    .collect::<Vec<_>>()
                    .join(" ");
                Ok(Some(format!("\"{joined}\"{suffix}")))
            }
        }
        AstNode::And(left, right) => {
            let l = render_positive(left)?;
            let r = render_positive(right)?;
            match (l, r) {
                (Some(a), Some(b)) => Ok(Some(format!("({a} AND {b})"))),
                (Some(a), None) | (None, Some(a)) => Ok(Some(a)),
                (None, None) => Ok(None),
            }
        }
        AstNode::Or(left, right) => {
            let l = render_positive(left)?;
            let r = render_positive(right)?;
            match (l, r) {
                (Some(a), Some(b)) => Ok(Some(format!("({a} OR {b})"))),
                (Some(a), None) | (None, Some(a)) => Ok(Some(a)),
                (None, None) => Ok(None),
            }
        }
        AstNode::Not { pos, .. } => Err(QueryError::new(
            "NOT (!) can only be combined with top-level AND; rewrite expressions like (a | !b)",
            *pos,
        )),
    }
}

fn flatten_and<'a>(node: &'a AstNode, out: &mut Vec<&'a AstNode>) {
    match node {
        AstNode::And(l, r) => {
            flatten_and(l, out);
            flatten_and(r, out);
        }
        other => out.push(other),
    }
}

fn collect_highlight_terms(node: &AstNode, out: &mut Vec<String>) {
    match node {
        AstNode::Term { text, .. } => {
            let trimmed = text.trim().trim_end_matches('*').trim();
            if !trimmed.is_empty() && !out.iter().any(|x| x.eq_ignore_ascii_case(trimmed)) {
                out.push(trimmed.to_string());
            }
            // Keep whole user-entered phrases intact (never push split single CJK characters
            // like "年"/"会" or "丹"/"东"/"港" into highlight slots). Only add a simplified
            // regional phrase equivalent if normalization maps to a distinct whole phrase.
            let norm = crate::tokenizer::normalize_cjk_phrases(trimmed);
            if norm != trimmed
                && !norm.is_empty()
                && !out.iter().any(|x| x.eq_ignore_ascii_case(&norm))
            {
                out.push(norm.into_owned());
            }
        }
        AstNode::And(l, r) | AstNode::Or(l, r) => {
            collect_highlight_terms(l, out);
            collect_highlight_terms(r, out);
        }
        AstNode::Not { .. } => {}
    }
}

/// Parses and compiles a user query string into an FTS5 [`CompiledQuery`].
pub fn compile_query(input: &str) -> Result<CompiledQuery, QueryError> {
    let ast = parse_query(input)?;
    let mut parts = Vec::new();
    flatten_and(&ast, &mut parts);

    let mut positives = Vec::new();
    let mut negatives = Vec::new();
    let mut highlight_terms = Vec::new();

    for part in parts {
        match part {
            AstNode::Not { child, .. } => {
                if let Some(expr) = render_positive(child)? {
                    negatives.push(expr);
                }
            }
            other => {
                collect_highlight_terms(other, &mut highlight_terms);
                if let Some(expr) = render_positive(other)? {
                    positives.push(expr);
                }
            }
        }
    }

    if positives.is_empty() && negatives.is_empty() {
        return Err(QueryError::new("query contains no searchable tokens", 1));
    }

    let positive = if positives.is_empty() {
        None
    } else {
        Some(positives.join(" AND "))
    };

    Ok(CompiledQuery {
        positive,
        negatives,
        highlight_terms,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compiles_and_or_grouping_and_implicit_and() {
        let q1 = compile_query("alpha & beta").expect("and");
        assert_eq!(q1.positive.as_deref(), Some("\"alpha\" AND \"beta\""));
        assert!(q1.negatives.is_empty());

        let q2 = compile_query("alpha beta").expect("implicit and");
        assert_eq!(q2.positive, q1.positive);

        let q3 = compile_query("(alpha | gamma) & !delta").expect("group + not");
        assert_eq!(q3.positive.as_deref(), Some("(\"alpha\" OR \"gamma\")"));
        assert_eq!(q3.negatives, vec!["\"delta\""]);
    }

    #[test]
    fn compiles_phrases_and_cjk_terms() {
        let phrase = compile_query("\"alpha beta\"").expect("phrase");
        assert_eq!(phrase.positive.as_deref(), Some("\"alpha beta\""));

        let cjk = compile_query("机器学习").expect("cjk");
        assert_eq!(cjk.positive.as_deref(), Some("\"机器 学习\""));

        let sub = compile_query("学习").expect("cjk 2-char");
        assert_eq!(sub.positive.as_deref(), Some("\"学习\""));
    }

    #[test]
    fn compiles_pure_negation_and_grouped_negation() {
        let pure = compile_query("!beta").expect("pure not");
        assert_eq!(pure.positive, None);
        assert_eq!(pure.negatives, vec!["\"beta\""]);

        let grouped = compile_query("!(alpha | beta)").expect("negated or");
        assert_eq!(grouped.positive, None);
        assert_eq!(grouped.negatives, vec!["(\"alpha\" OR \"beta\")"]);
    }

    #[test]
    fn compiles_camel_case_with_backward_compatible_or_expansion() {
        let q1 = compile_query("UserProfile").expect("camel");
        assert_eq!(
            q1.positive.as_deref(),
            Some("(\"userprofile\" OR \"user profile\")")
        );
        let q2 = compile_query("HTTPTimeout*").expect("acronym prefix");
        assert_eq!(
            q2.positive.as_deref(),
            Some("(\"httptimeout\"* OR \"http timeout\"*)")
        );
        // Plain lowercase/UPPERCASE words stay simple single tokens.
        let q3 = compile_query("ISO27001").expect("plain");
        assert_eq!(q3.positive.as_deref(), Some("\"iso27001\""));
    }

    #[test]
    fn compiles_prefix_wildcards() {
        let w1 = compile_query("doc_202*").expect("wildcard");
        assert_eq!(w1.positive.as_deref(), Some("\"doc 202\"*"));
        let w2 = compile_query("alpha* & !beta").expect("wildcard + not");
        assert_eq!(w2.positive.as_deref(), Some("\"alpha\"*"));
        assert_eq!(w2.negatives, vec!["\"beta\""]);
    }

    #[test]
    fn extracts_inline_modifiers_cleanly() {
        let m = extract_inline_modifiers(
            "合同 ext:pdf,ofd path:财务 size:>10kb size:<5mb mtime:7d regex:HT-\\d{4}",
        );
        assert_eq!(m.residual_query, "合同");
        assert_eq!(m.exts, vec![".pdf".to_string(), ".ofd".to_string()]);
        assert_eq!(m.path_contains.as_deref(), Some("财务"));
        assert_eq!(m.min_size, Some(10 * 1024));
        assert_eq!(m.max_size, Some(5 * 1024 * 1024));
        assert!(m.min_mtime.is_some());
        assert_eq!(m.regex_pattern.as_deref(), Some(r"HT-\d{4}"));

        let slash = extract_inline_modifiers("/INV-[0-9]{4}/ name:cwbb");
        assert_eq!(slash.regex_pattern.as_deref(), Some("INV-[0-9]{4}"));
        assert!(slash.name_only);
        assert_eq!(slash.residual_query, "cwbb");
    }

    #[test]
    fn rejects_invalid_syntax_with_positions() {
        let e1 = compile_query("").expect_err("empty");
        assert_eq!(e1.position, 1);

        let e2 = compile_query("alpha \"unclosed").expect_err("unclosed quote");
        assert_eq!(e2.position, 7);

        let e3 = compile_query("(alpha | !beta)").expect_err("not inside or");
        assert_eq!(e3.position, 10);

        let e4 = compile_query("(alpha & beta").expect_err("missing rparen");
        assert!(e4.position > 1);
    }
}
