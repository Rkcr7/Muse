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
    /// Verbatim code lines, indentation preserved, rendered monospace.
    Code { lines: Vec<String> },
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
            let mut code = Vec::new();
            for l in lines.by_ref() {
                if l.trim_start().starts_with("```") {
                    break;
                }
                code.push(l.to_string());
            }
            blocks.push(Block::Code { lines: code });
        } else if let Some((level, rest)) = heading(lt) {
            flush_para(&mut blocks, &mut para);
            blocks.push(Block::Heading { level, spans: parse_inline(rest) });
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
            push(&mut spans, &mut buf, bold, italic);
            italic = !italic;
            i += 1;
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
    merged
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
    fn fenced_code_is_verbatim() {
        let b = parse("intro\n```\ndef f(x):\n    return x\n```\nouttro");
        assert_eq!(b.len(), 3);
        assert_eq!(b[1], Block::Code { lines: vec!["def f(x):".into(), "    return x".into()] });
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
