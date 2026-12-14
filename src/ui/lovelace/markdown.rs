// SPDX-License-Identifier: GPL-3.0-only
//! Markdown of markdown cards as Pango markup: headings, bold, italic, strikethrough, code, links,
//! lists, quotes and rules; HTML tags Home Assistant users often write (<b>, <br>, <ha-icon>,
//! <ha-alert>, <center>) are kept where Pango has them and dropped otherwise. Templates are
//! rendered by Home Assistant (render_template) before this.

fn esc(s: &str) -> String {
    gtk::glib::markup_escape_text(s).to_string()
}

/// Inline markup of one line; when its marks don't nest properly, the line as plain text.
fn inline(line: &str) -> String {
    let m = inline_marks(line);
    // Links are GtkLabel's own markup, not Pango's: left out of the check.
    let mut check = m.replace("</a>", "");
    while let Some(i) = check.find("<a href=\"") {
        match check[i..].find("\">") {
            Some(j) => check.replace_range(i..i + j + 2, ""),
            None => break,
        }
    }
    if gtk::pango::parse_markup(&check, '\0').is_ok() {
        return m;
    }
    let plain: String = line.chars().filter(|c| !matches!(c, '*' | '~' | '`')).collect();
    let mut no_tags = String::new();
    let mut in_tag = false;
    for c in plain.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if !in_tag => no_tags.push(c),
            _ => {}
        }
    }
    esc(&no_tags)
}

/// Inline markup of one line: **bold**, *italic*/_italic_, ~~strike~~, `code`, [text](url), <tags>.
fn inline_marks(line: &str) -> String {
    let mut out = String::new();
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0;
    let mut bold = false;
    let mut italic = false;
    let mut strike = false;
    let rest = |i: usize| chars[i..].iter().collect::<String>();
    while i < chars.len() {
        let c = chars[i];
        let r = rest(i);
        if r.starts_with("**") || r.starts_with("__") {
            out.push_str(if bold { "</b>" } else { "<b>" });
            bold = !bold;
            i += 2;
        } else if r.starts_with("~~") {
            out.push_str(if strike { "</s>" } else { "<s>" });
            strike = !strike;
            i += 2;
        } else if (c == '*' || c == '_') && (italic || chars.get(i + 1).is_some_and(|n| !n.is_whitespace())) && !(c == '_' && i > 0 && chars[i - 1].is_alphanumeric()) {
            out.push_str(if italic { "</i>" } else { "<i>" });
            italic = !italic;
            i += 1;
        } else if c == '`' {
            match chars[i + 1..].iter().position(|x| *x == '`') {
                Some(end) => {
                    let code: String = chars[i + 1..i + 1 + end].iter().collect();
                    out.push_str(&format!("<tt>{}</tt>", esc(&code)));
                    i += end + 2;
                }
                None => {
                    out.push('`');
                    i += 1;
                }
            }
        } else if c == '!' && chars.get(i + 1) == Some(&'[') {
            // Images aren't shown: their description is.
            if let Some((text, _, used)) = link(&chars[i + 1..]) {
                out.push_str(&esc(&text));
                i += 1 + used;
            } else {
                out.push('!');
                i += 1;
            }
        } else if c == '[' {
            if let Some((text, url, used)) = link(&chars[i..]) {
                out.push_str(&format!("<a href=\"{}\">{}</a>", esc(&url), esc(&text)));
                i += used;
            } else {
                out.push_str("[");
                i += 1;
            }
        } else if c == '<' {
            match chars[i..].iter().position(|x| *x == '>') {
                Some(end) => {
                    let tag: String = chars[i + 1..i + end].iter().collect();
                    out.push_str(&html_tag(&tag));
                    i += end + 1;
                }
                None => {
                    out.push_str("&lt;");
                    i += 1;
                }
            }
        } else {
            out.push_str(&esc(&c.to_string()));
            i += 1;
        }
    }
    if italic {
        out.push_str("</i>");
    }
    if bold {
        out.push_str("</b>");
    }
    if strike {
        out.push_str("</s>");
    }
    out
}

/// [text](url) at the start: (text, url, characters used).
fn link(chars: &[char]) -> Option<(String, String, usize)> {
    let close = chars.iter().position(|c| *c == ']')?;
    if chars.get(close + 1) != Some(&'(') {
        return None;
    }
    let end = chars[close + 2..].iter().position(|c| *c == ')')? + close + 2;
    let text: String = chars[1..close].iter().collect();
    let url: String = chars[close + 2..end].iter().collect();
    Some((text, url.split_whitespace().next().unwrap_or("").to_string(), end + 1))
}

fn html_tag(tag: &str) -> String {
    let t = tag.trim().to_lowercase();
    let name = t.trim_start_matches('/').split(|c: char| c.is_whitespace() || c == '/').next().unwrap_or("");
    let closing = t.starts_with('/');
    match name {
        "b" | "strong" => (if closing { "</b>" } else { "<b>" }).into(),
        "i" | "em" => (if closing { "</i>" } else { "<i>" }).into(),
        "u" => (if closing { "</u>" } else { "<u>" }).into(),
        "s" | "del" => (if closing { "</s>" } else { "<s>" }).into(),
        "small" => (if closing { "</small>" } else { "<small>" }).into(),
        "big" => (if closing { "</big>" } else { "<big>" }).into(),
        "code" => (if closing { "</tt>" } else { "<tt>" }).into(),
        "br" => "\n".into(),
        _ => String::new(),
    }
}

/// The whole text as Pango markup.
pub fn to_markup(md: &str) -> String {
    let mut out: Vec<String> = vec![];
    let mut in_code = false;
    let mut number = 0;
    for raw in md.replace("\r\n", "\n").lines() {
        let line = raw.trim_end();
        if line.trim_start().starts_with("```") {
            in_code = !in_code;
            continue;
        }
        if in_code {
            out.push(format!("<tt>{}</tt>", esc(line)));
            continue;
        }
        let t = line.trim_start();
        if t.is_empty() {
            number = 0;
            out.push(String::new());
            continue;
        }
        if let Some(h) = t.strip_prefix('#') {
            let level = 1 + h.chars().take_while(|c| *c == '#').count();
            let text = h.trim_start_matches('#').trim();
            let size = match level {
                1 => "x-large",
                2 => "large",
                _ => "medium",
            };
            out.push(format!("<span size=\"{size}\" weight=\"bold\">{}</span>", inline(text)));
        } else if t == "---" || t == "***" || t == "___" {
            out.push("<span alpha=\"40%\">────────────</span>".into());
        } else if let Some(q) = t.strip_prefix('>') {
            out.push(format!("<i>│ {}</i>", inline(q.trim())));
        } else if let Some(item) = t.strip_prefix("- ").or_else(|| t.strip_prefix("* ")).or_else(|| t.strip_prefix("+ ")) {
            let indent = (line.len() - t.len()) / 2;
            out.push(format!("{}• {}", "  ".repeat(indent), inline(item)));
        } else if let Some((n, item)) = t.split_once(". ").filter(|(n, _)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit())) {
            number += 1;
            let _ = n;
            out.push(format!("{number}. {}", inline(item)));
        } else {
            out.push(inline(t));
        }
    }
    // Paragraphs: single blank lines between blocks.
    let mut s = out.join("\n");
    while s.contains("\n\n\n") {
        s = s.replace("\n\n\n", "\n\n");
    }
    s.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markup() {
        assert_eq!(to_markup("**Hi** *there*"), "<b>Hi</b> <i>there</i>");
        assert_eq!(to_markup("# Title"), "<span size=\"x-large\" weight=\"bold\">Title</span>");
        assert_eq!(to_markup("- a\n- b"), "• a\n• b");
        assert_eq!(to_markup("[HA](https://example.org)"), "<a href=\"https://example.org\">HA</a>");
        assert_eq!(to_markup("a <b>c</b> & <ha-icon icon=\"mdi:x\"></ha-icon>"), "a <b>c</b> &amp;");
        assert_eq!(to_markup("snake_case_word"), "snake_case_word");
        // Valid markup for Pango.
        for s in ["**a *b** c*", "`x<y`", "<b>open", "1. one\n2. two"] {
            assert!(gtk::pango::parse_markup(&to_markup(s), '\0').is_ok(), "{s}");
        }
    }
}
