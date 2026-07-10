//! A small, pragmatic Markdown parser for Muse replies. Not full CommonMark —
//! just what a chat reply actually uses: paragraphs, fenced code blocks,
//! headings, list items, and inline **bold** / *italic* / `code`. Produces a
//! flat block list the typeset renderer flows onto notebook pages. Pure and
//! unit-tested; no rendering here.

/// An inline run of text with its style flags.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
}

impl Span {
    fn plain(text: String, bold: bool, italic: bool) -> Self {
        Span { text, bold, italic, code: false }
    }
    fn code(text: String) -> Self {
        Span { text, bold: false, italic: false, code: true }
    }
}

/// A block-level element.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
    Heading { level: u8, spans: Vec<Span> },
    Paragraph { spans: Vec<Span> },
    /// Verbatim code lines, indentation preserved, rendered monospace. `lang`
    /// is the fence's info string (```python → Some("python")), if any.
    Code { lang: Option<String>, lines: Vec<String> },
    /// A ```draw block: vector-diagram commands, rendered as a colored figure.
    Diagram { src: Vec<String> },
    /// A ```table block: pipe-delimited rows, rendered as a real grid.
    Table { src: Vec<String> },
    /// A list item; `ordered` carries the number for "1." style, None for bullets.
    ListItem { ordered: Option<u32>, spans: Vec<Span> },
}

/// Parse a reply into blocks.
pub fn parse(md: &str) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut para: Vec<String> = Vec::new();
    let mut lines = md.lines().peekable();

    while let Some(raw) = lines.next() {
        let line = raw.trim_end();
        let lt = line.trim_start();

        if lt.starts_with("```") {
            flush_para(&mut blocks, &mut para);
            // Info string after the fence (```python, ```rust …) → language tag.
            let info = lt.trim_start_matches('`').trim();
            let lang = info
                .split_whitespace()
                .next()
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            let first = info.split_whitespace().next();
            let is_draw = matches!(first, Some("draw") | Some("diagram") | Some("muse-draw"));
            let is_table = matches!(first, Some("table") | Some("grid"));
            let mut code = Vec::new();
            for l in lines.by_ref() {
                if l.trim_start().starts_with("```") {
                    break;
                }
                code.push(l.to_string());
            }
            if is_draw {
                blocks.push(Block::Diagram { src: code });
            } else if is_table {
                blocks.push(Block::Table { src: code });
            } else {
                blocks.push(Block::Code { lang, lines: code });
            }
        } else if is_pipe_row(lt) {
            // A bare Markdown pipe table. The guide asks for a ```table fence, but a
            // model reaching for familiar Markdown is common, and printing `| :--- |`
            // on the page is the worst possible outcome. A run of pipe rows is
            // unambiguous, so render it as the real grid it obviously is.
            flush_para(&mut blocks, &mut para);
            let mut src = vec![lt.to_string()];
            while let Some(peek) = lines.peek() {
                if !is_pipe_row(peek.trim_start()) {
                    break;
                }
                src.push(lines.next().unwrap().trim_start().to_string());
            }
            blocks.push(Block::Table { src });
        } else if let Some((level, rest)) = heading(lt) {
            flush_para(&mut blocks, &mut para);
            blocks.push(Block::Heading { level, spans: parse_inline(rest) });
        } else if let Some(rest) = lt.strip_prefix("> ").or_else(|| lt.strip_prefix(">")) {
            // Blockquote: the quote bar doesn't render here, so keep the text as
            // an ordinary paragraph line rather than showing a literal '>'.
            para.push(rest.to_string());
        } else if let Some((ordered, rest)) = list_item(lt) {
            flush_para(&mut blocks, &mut para);
            blocks.push(Block::ListItem { ordered, spans: parse_inline(rest) });
        } else if lt.is_empty() || is_hr(lt) {
            // Blank line or a horizontal rule (---, ***, ___) ends a paragraph;
            // the rule itself is not rendered (it would just be a stray line).
            flush_para(&mut blocks, &mut para);
        } else {
            para.push(line.to_string());
        }
    }
    flush_para(&mut blocks, &mut para);
    blocks
}

fn flush_para(blocks: &mut Vec<Block>, para: &mut Vec<String>) {
    if para.is_empty() {
        return;
    }
    let joined = para.join(" ");
    para.clear();
    blocks.push(Block::Paragraph { spans: parse_inline(&joined) });
}

/// A horizontal rule: a line of only -, *, or _ (three or more, one kind).
/// A row of a bare Markdown pipe table: `| Algorithm | Time |`.
///
/// Requires a leading pipe and at least two in total, so an ordinary sentence that
/// merely contains a `|` is never mistaken for a table.
fn is_pipe_row(s: &str) -> bool {
    s.starts_with('|') && s.matches('|').count() >= 2
}

fn is_hr(s: &str) -> bool {
    for c in ['-', '*', '_'] {
        if s.len() >= 3 && s.chars().all(|ch| ch == c) {
            return true;
        }
    }
    false
}

/// `#`..`######` followed by a space → (level, rest).
fn heading(s: &str) -> Option<(u8, &str)> {
    let hashes = s.chars().take_while(|&c| c == '#').count();
    if (1..=6).contains(&hashes) && s.as_bytes().get(hashes) == Some(&b' ') {
        Some((hashes as u8, s[hashes + 1..].trim_start()))
    } else {
        None
    }
}

/// `- ` / `* ` bullet, or `N. ` ordered → (ordered?, rest).
fn list_item(s: &str) -> Option<(Option<u32>, &str)> {
    if let Some(rest) = s.strip_prefix("- ").or_else(|| s.strip_prefix("* ")) {
        return Some((None, rest));
    }
    let digits: String = s.chars().take_while(|c| c.is_ascii_digit()).collect();
    if !digits.is_empty() {
        let after = &s[digits.len()..];
        if let Some(rest) = after.strip_prefix(". ") {
            return Some((digits.parse().ok(), rest));
        }
    }
    None
}

/// Parse inline `code`, **bold**, *italic* / _italic_ into styled spans.
/// Inline code wins and suppresses formatting inside it.
pub fn parse_inline(s: &str) -> Vec<Span> {
    let ch: Vec<char> = s.chars().collect();
    let mut spans = Vec::new();
    let mut buf = String::new();
    let mut bold = false;
    let mut italic = false;
    let mut i = 0;
    let push = |spans: &mut Vec<Span>, buf: &mut String, b: bool, it: bool| {
        if !buf.is_empty() {
            spans.push(Span::plain(std::mem::take(buf), b, it));
        }
    };
    while i < ch.len() {
        let c = ch[i];
        if c == '`' {
            // inline code up to the next backtick (or end).
            push(&mut spans, &mut buf, bold, italic);
            let mut j = i + 1;
            let mut code = String::new();
            while j < ch.len() && ch[j] != '`' {
                code.push(ch[j]);
                j += 1;
            }
            if j < ch.len() {
                spans.push(Span::code(code));
                i = j + 1;
            } else {
                // no closing backtick: treat the '`' as literal text
                buf.push('`');
                i += 1;
            }
        } else if c == '*' && i + 1 < ch.len() && ch[i + 1] == '*' {
            push(&mut spans, &mut buf, bold, italic);
            bold = !bold;
            i += 2;
        } else if c == '*' || c == '_' {
            // Emphasis only at a flanking boundary: an opener must be followed
            // by non-space, a closer preceded by non-space, and never inside a
            // word — so `snake_case` and `2 * 3` stay literal.
            let prev_alnum = i
                .checked_sub(1)
                .and_then(|j| ch.get(j))
                .map_or(false, |c| c.is_alphanumeric());
            let prev_ws = i
                .checked_sub(1)
                .and_then(|j| ch.get(j))
                .map_or(true, |c| c.is_whitespace());
            let next = ch.get(i + 1);
            let next_ws = next.map_or(true, |c| c.is_whitespace());
            let intraword = prev_alnum && next.map_or(false, |c| c.is_alphanumeric());
            let can_toggle = !intraword && if italic { !prev_ws } else { !next_ws };
            if can_toggle {
                push(&mut spans, &mut buf, bold, italic);
                italic = !italic;
            } else {
                buf.push(c);
            }
            i += 1;
        } else if c == '[' {
            // Markdown link [text](url): keep the text (styled by the current
            // bold/italic), drop the URL — links don't render on this panel.
            if let Some((text, consumed)) = parse_link(&ch, i) {
                buf.push_str(&text);
                i += consumed;
            } else {
                buf.push('[');
                i += 1;
            }
        } else {
            buf.push(c);
            i += 1;
        }
    }
    push(&mut spans, &mut buf, bold, italic);
    // Coalesce adjacent runs with identical styling (e.g. a flushed buffer
    // split by a literal marker) so the output is minimal. Code spans stay
    // separate — they render in a distinct face.
    let mut merged: Vec<Span> = Vec::new();
    for s in spans {
        if let Some(last) = merged.last_mut() {
            if !last.code && !s.code && last.bold == s.bold && last.italic == s.italic {
                last.text.push_str(&s.text);
                continue;
            }
        }
        merged.push(s);
    }
    // Convert any LaTeX / math Unicode the model slipped in (against the rules)
    // into font-safe ASCII — but NEVER inside inline `code`, which is verbatim.
    for s in &mut merged {
        if !s.code {
            s.text = sanitize_math(&s.text);
        }
    }
    merged
}

/// Turn LaTeX-isms and non-renderable math Unicode into font-safe ASCII, so math
/// the model emits reads correctly instead of showing raw source like
/// "$\rightarrow$" or a tofu "→". Prose only — the caller never runs this on code.
pub fn sanitize_math(s: &str) -> String {
    // Fast path: plain ASCII prose with no `\` or `$` needs nothing.
    if s.is_ascii() && !s.contains('\\') && !s.contains('$') {
        return s.to_string();
    }
    // 1. Drop LaTeX delimiters, keeping the inner content: \(..\), \[..\], and
    //    $..$ / $$..$$ (the last only when the inner looks like math — contains a
    //    backslash — so currency such as "$5" or "$5 and $6" is left untouched).
    let t = s
        .replace("\\(", "")
        .replace("\\)", "")
        .replace("\\[", "")
        .replace("\\]", "");
    let t = strip_dollar_math(&t);
    // 2. Convert `\commands` and math-symbol Unicode to ASCII.
    convert_math(&t)
}

/// Unwrap `$…$` / `$$…$$` only when the inner span contains a backslash (real
/// math); leave lone/currency dollars alone.
fn strip_dollar_math(s: &str) -> String {
    let ch: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < ch.len() {
        if ch[i] == '$' {
            let dbl = ch.get(i + 1) == Some(&'$');
            let start = if dbl { i + 2 } else { i + 1 };
            let mut j = start;
            while j < ch.len() && ch[j] != '$' {
                j += 1;
            }
            if j < ch.len() {
                let inner: String = ch[start..j].iter().collect();
                if inner.contains('\\') {
                    out.push_str(&inner);
                    i = j + if dbl && ch.get(j + 1) == Some(&'$') { 2 } else { 1 };
                    continue;
                }
            }
            out.push('$');
            i += 1;
        } else {
            out.push(ch[i]);
            i += 1;
        }
    }
    out
}

/// Convert `\command` sequences and math-symbol Unicode to font-safe ASCII.
/// Unknown `\foo` drops the backslash (keeps the word, still readable).
fn convert_math(s: &str) -> String {
    const CMD: &[(&str, &str)] = &[
        ("longrightarrow", "-->"), ("rightarrow", "->"), ("Rightarrow", "=>"),
        ("longleftarrow", "<--"), ("leftrightarrow", "<->"), ("Leftrightarrow", "<=>"),
        ("leftarrow", "<-"), ("Leftarrow", "<="), ("implies", "=>"), ("iff", "<=>"),
        ("to", "->"), ("gets", "<-"), ("mapsto", "->"),
        ("leq", "<="), ("geq", ">="), ("neq", "!="), ("le", "<="), ("ge", ">="),
        ("ne", "!="), ("times", "x"), ("cdot", "."), ("div", "/"), ("pm", "+/-"),
        ("approx", "~"), ("equiv", "=="), ("ldots", "..."), ("cdots", "..."),
        ("dots", "..."), ("infty", "inf"),
    ];
    let ch: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < ch.len() {
        let c = ch[i];
        if c == '\\' && ch.get(i + 1).map_or(false, |x| x.is_ascii_alphabetic()) {
            let mut j = i + 1;
            while j < ch.len() && ch[j].is_ascii_alphabetic() {
                j += 1;
            }
            let name: String = ch[i + 1..j].iter().collect();
            match CMD.iter().find(|(k, _)| *k == name) {
                Some((_, v)) => out.push_str(v),
                None => out.push_str(&name),
            }
            i = j;
        } else {
            match c {
                '→' => out.push_str("->"),
                '←' => out.push_str("<-"),
                '↔' => out.push_str("<->"),
                '⇒' => out.push_str("=>"),
                '⇐' => out.push_str("<="),
                '⇔' => out.push_str("<=>"),
                '≤' => out.push_str("<="),
                '≥' => out.push_str(">="),
                '≠' => out.push_str("!="),
                '≈' => out.push('~'),
                '≡' => out.push_str("=="),
                '×' => out.push('x'),
                '÷' => out.push('/'),
                '±' => out.push_str("+/-"),
                '·' => out.push('.'),
                _ => out.push(c),
            }
            i += 1;
        }
    }
    out
}

/// Parse a `[text](url)` link (or a bare `[text]`) whose `[` is at `start`.
/// Returns (link text, number of chars consumed), or None if there's no
/// closing `]`. The URL, when present, is skipped.
fn parse_link(ch: &[char], start: usize) -> Option<(String, usize)> {
    let close = ch[start + 1..].iter().position(|&c| c == ']')? + start + 1;
    let text: String = ch[start + 1..close].iter().collect();
    let mut end = close + 1;
    if ch.get(end) == Some(&'(') {
        if let Some(rel) = ch[end + 1..].iter().position(|&c| c == ')') {
            end = end + 1 + rel + 1;
        }
    }
    Some((text, end - start))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_paragraph() {
        let b = parse("hello world");
        assert_eq!(b, vec![Block::Paragraph { spans: vec![Span::plain("hello world".into(), false, false)] }]);
    }

    #[test]
    fn wraps_soft_lines_into_one_paragraph_split_on_blank() {
        let b = parse("line one\nline two\n\nsecond para");
        assert_eq!(b.len(), 2);
        assert!(matches!(&b[0], Block::Paragraph { spans } if spans[0].text == "line one line two"));
        assert!(matches!(&b[1], Block::Paragraph { spans } if spans[0].text == "second para"));
    }

    #[test]
    fn a_bare_markdown_pipe_table_becomes_a_real_grid() {
        // The guide asks for a ```table fence, but models reach for Markdown. Left as
        // prose this prints `| :--- |` on the page.
        let b = parse("intro\n\n| Algo | Time |\n| :--- | :--- |\n| Merge | O(n log n) |\n\nafter");
        let tables: Vec<_> = b
            .iter()
            .filter_map(|x| match x {
                Block::Table { src } => Some(src),
                _ => None,
            })
            .collect();
        assert_eq!(tables.len(), 1, "the pipe rows must form one table: {b:?}");
        assert_eq!(tables[0].len(), 3, "header, separator and body row are captured");
        // The prose around it survives as prose.
        assert!(b.iter().any(|x| matches!(x, Block::Paragraph { .. })), "{b:?}");
    }

    #[test]
    fn a_sentence_containing_a_pipe_is_not_a_table() {
        let b = parse("Use grep foo | wc -l to count them.");
        assert!(!b.iter().any(|x| matches!(x, Block::Table { .. })), "{b:?}");
        let b = parse("| only one pipe starts this");
        assert!(!b.iter().any(|x| matches!(x, Block::Table { .. })), "{b:?}");
    }

    #[test]
    fn fenced_code_is_verbatim() {
        let b = parse("intro\n```\ndef f(x):\n    return x\n```\nouttro");
        assert_eq!(b.len(), 3);
        assert_eq!(b[1], Block::Code { lang: None, lines: vec!["def f(x):".into(), "    return x".into()] });
    }

    #[test]
    fn fenced_code_captures_language() {
        let b = parse("```python\nx = 1\n```");
        assert_eq!(b[0], Block::Code { lang: Some("python".into()), lines: vec!["x = 1".into()] });
    }

    #[test]
    fn intraword_underscore_and_star_are_literal() {
        // snake_case and "2 * 3" must NOT become italic.
        let s = parse_inline("my_var_name and 2 * 3");
        assert_eq!(s, vec![Span::plain("my_var_name and 2 * 3".into(), false, false)]);
    }

    #[test]
    fn link_keeps_text_drops_url() {
        let s = parse_inline("see [the docs](http://x.y) now");
        assert_eq!(s, vec![Span::plain("see the docs now".into(), false, false)]);
    }

    #[test]
    fn blockquote_marker_is_stripped() {
        let b = parse("> quoted line");
        assert!(matches!(&b[0], Block::Paragraph { spans } if spans[0].text == "quoted line"));
    }

    #[test]
    fn latex_math_becomes_ascii() {
        assert_eq!(sanitize_math("'r' == 'r' $\\rightarrow$ Match"), "'r' == 'r' -> Match");
        assert_eq!(sanitize_math("if x \\leq 5 and y \\geq 3"), "if x <= 5 and y >= 3");
        assert_eq!(sanitize_math("\\(a \\times b\\)"), "a x b");
        assert_eq!(sanitize_math("left → right ← back"), "left -> right <- back");
        // Currency (no backslash inside) is left untouched.
        assert_eq!(sanitize_math("it costs $5 and $6"), "it costs $5 and $6");
        // Plain prose is unchanged (fast path).
        assert_eq!(sanitize_math("just normal words"), "just normal words");
    }

    #[test]
    fn code_spans_are_not_sanitized() {
        // A backslash escape inside inline `code` must survive verbatim.
        let s = parse_inline("newline is `\\n` here");
        assert!(s.iter().any(|sp| sp.code && sp.text == "\\n"));
    }

    #[test]
    fn headings_and_lists() {
        let b = parse("## Title\n- first\n- second\n1. one");
        assert_eq!(b[0], Block::Heading { level: 2, spans: vec![Span::plain("Title".into(), false, false)] });
        assert_eq!(b[1], Block::ListItem { ordered: None, spans: vec![Span::plain("first".into(), false, false)] });
        assert_eq!(b[3], Block::ListItem { ordered: Some(1), spans: vec![Span::plain("one".into(), false, false)] });
    }

    #[test]
    fn inline_bold_italic_code() {
        let s = parse_inline("a **b** c *d* `e`");
        assert_eq!(s, vec![
            Span::plain("a ".into(), false, false),
            Span::plain("b".into(), true, false),
            Span::plain(" c ".into(), false, false),
            Span::plain("d".into(), false, true),
            Span::plain(" ".into(), false, false),
            Span::code("e".into()),
        ]);
    }

    #[test]
    fn unclosed_backtick_is_literal() {
        let s = parse_inline("a `b");
        assert_eq!(s, vec![Span::plain("a `b".into(), false, false)]);
    }
}
