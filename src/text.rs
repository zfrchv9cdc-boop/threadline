//! Small text tools. Lengths are counted in UTF-16 units and spaces are the ones JavaScript knows,
//! so notes and fingerprints written by earlier versions stay valid.

use std::collections::HashSet;
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

pub fn space(c: char) -> bool {
    matches!(c, '\t'..='\r' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}' | '\u{feff}')
}

pub fn trim(s: &str) -> &str {
    s.trim_matches(space)
}

/// One line, with single spaces.
pub fn flat(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for part in s.split(space).filter(|p| !p.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(part);
    }
    out
}

pub fn len(s: &str) -> usize {
    s.chars().map(char::len_utf16).sum()
}

pub fn first(s: &str, max: usize) -> &str {
    let mut n = 0;
    for (i, c) in s.char_indices() {
        n += c.len_utf16();
        if n > max {
            return &s[..i];
        }
    }
    s
}

pub fn cut(s: &str, max: usize) -> String {
    if len(s) <= max {
        return s.to_owned();
    }
    first(s, max - 1).trim_end_matches(space).to_owned() + "…"
}

fn letter(c: char) -> bool {
    c.is_numeric() || (c.is_alphabetic() && !is_combining_mark(c))
}

pub fn has_word(s: &str) -> bool {
    let letters: Vec<bool> = s.chars().map(|c| letter(c) && !c.is_numeric()).collect();
    letters.windows(2).any(|w| w[0] && w[1])
}

pub fn slugify(s: &str) -> String {
    let mut out = String::new();
    for c in flat(s).to_lowercase().nfkd() {
        if letter(c) {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let out = first(out.trim_end_matches('-'), 60).trim_end_matches('-');
    if out.is_empty() { "memory" } else { out }.to_owned()
}

fn words(lower: &str) -> impl Iterator<Item = &str> {
    lower
        .split(|c| !(letter(c) || matches!(c, '_' | '.' | '+' | '#' | '-')))
        .map(|w| w.trim_start_matches(|c| !letter(c)))
        .filter(|w| !w.is_empty())
}

const STOP: &str = "a an and are as at be been but by can cant could did do does dont for from get got had has have hello help hi how i if in into is it its just let like make me my need no not now of ok on one or our out please run should so some than that the their them then there these they this to too up us use using used user users want was we what when where which who why will with would yes you your add also all any new file files code claude always never write work create build fix show tell give set change update check see look good first after before only more most other each every about error failed";

pub fn terms(text: &str, max: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for w in words(&flat(text).to_lowercase()) {
        let t = w.trim_end_matches(['.', '-', '_']);
        if len(t) < 3 || STOP.split(' ').any(|s| s == t) || t.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        if !out.iter().any(|x| x == t) {
            out.push(t.to_owned());
        }
        if out.len() >= max {
            break;
        }
    }
    out
}

pub fn stem(t: &str) -> &str {
    ["ing", "ed", "es", "s"]
        .iter()
        .find_map(|end| t.strip_suffix(end))
        .unwrap_or(t)
}

pub fn wordset(s: &str) -> HashSet<String> {
    terms(s, 400).iter().map(|t| stem(t).to_owned()).collect()
}

pub fn similarity(a: &str, b: &str) -> f64 {
    let (a, b) = (wordset(a), wordset(b));
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let both = a.intersection(&b).count();
    both as f64 / (a.len() + b.len() - both) as f64
}

/// Every word a note can be found by, with its parts and its stem (marked with ~).
pub fn index(text: &str) -> HashSet<String> {
    let mut out = HashSet::new();
    for w in words(&text.to_lowercase()) {
        out.insert(w.to_owned());
        out.extend(
            w.split(['-', '_', '.'])
                .filter(|p| !p.is_empty())
                .map(str::to_owned),
        );
        if len(stem(w)) >= 4 {
            out.insert(format!("~{}", stem(w)));
        }
    }
    out
}

pub fn found(index: &HashSet<String>, word: &str) -> bool {
    let s = stem(word);
    index.contains(word) || (len(s) >= 4 && index.contains(&format!("~{s}")))
}

/// Leaves out what programs added to a message, so only typed words count.
pub fn own_words(text: &str) -> String {
    const WHOLE: [&str; 4] = [
        "system-reminder",
        "agent-message",
        "pasted_content",
        "task-notification",
    ];
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let name = |s: &str| -> Option<usize> {
        for p in ["local-command-", "command-"] {
            if let Some(rest) = s.strip_prefix(p) {
                let n = rest.find(|c| !word(c)).unwrap_or(rest.len());
                return (n > 0).then_some(p.len() + n);
            }
        }
        let n = WHOLE.iter().find(|w| s.starts_with(**w))?.len();
        (!s[n..].starts_with(word)).then_some(n)
    };
    let (mut out, mut rest) = (String::new(), text);
    while let Some(at) = rest.find('<') {
        let tag = &rest[at + 1..];
        let Some((n, open)) = name(tag).and_then(|n| Some((n, tag.find('>')?))) else {
            out.push_str(&rest[..=at]);
            rest = tag;
            continue;
        };
        out.push_str(&rest[..at]);
        out.push(' ');
        let inner = &tag[open + 1..];
        let close = format!("</{}", &tag[..n]);
        rest = inner
            .find(&close)
            .and_then(|i| Some(&inner[i + inner[i..].find('>')? + 1..]))
            .unwrap_or("");
    }
    out + rest
}

/// The same error with other paths and numbers gets the same key.
pub fn error_shape(line: &str) -> String {
    let line = line.to_lowercase();
    let (mut out, mut rest) = (String::new(), line.as_str());
    let run = |s: &str, ok: fn(char) -> bool| s.find(|c| !ok(c)).unwrap_or(s.len());
    let solid = |c: char| !space(c);
    let hex = |c: char| matches!(c, '0'..='9' | 'a'..='f');
    while let Some(c) = rest.chars().next() {
        let b = rest.as_bytes();
        let drive = c.is_ascii_lowercase()
            && b.get(1) == Some(&b':')
            && matches!(b.get(2), Some(b'/' | b'\\'));
        let n = if drive && run(&rest[3..], solid) > 0 {
            3 + run(&rest[3..], solid)
        } else if c == '/' && run(&rest[1..], solid) > 0 {
            1 + run(&rest[1..], solid)
        } else if rest.starts_with("0x") && run(&rest[2..], hex) > 0 {
            2 + run(&rest[2..], hex)
        } else if run(rest, hex) >= 8 {
            run(rest, hex)
        } else {
            run(rest, |c| c.is_ascii_digit())
        };
        if n > 0 {
            out.push('#');
            rest = &rest[n..];
        } else {
            out.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    first(&out, 160).to_owned()
}

/// Days since 1970 to a date, and back (the usual calendar rules).
pub fn day(ms: i64) -> String {
    let z = ms.div_euclid(86_400_000) + 719_468;
    let (era, doe) = (z.div_euclid(146_097), z.rem_euclid(146_097));
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (
        doy - (153 * mp + 2) / 5 + 1,
        if mp < 10 { mp + 3 } else { mp - 9 },
    );
    format!("{:04}-{m:02}-{d:02}", yoe + era * 400 + i64::from(m <= 2))
}

/// Reads the times Claude Code writes, such as 2026-12-22T19:43:01.123Z. Anything else is 0.
pub fn time(s: &str) -> i64 {
    let n = |r: std::ops::Range<usize>| s.get(r).and_then(|x| x.parse::<i64>().ok());
    let read = || {
        let (y, m, d) = (n(0..4)?, n(5..7)?, n(8..10)?);
        let (h, min, sec) = (n(11..13)?, n(14..16)?, n(17..19)?);
        let ms = if s.get(19..20) == Some(".") {
            n(20..23)?
        } else {
            0
        };
        let y = y - i64::from(m <= 2);
        let (era, yoe) = (y.div_euclid(400), y.rem_euclid(400));
        let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
        let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
        Some(((days * 24 + h) * 60 + min) * 60_000 + sec * 1000 + ms)
    };
    if s.ends_with('Z') {
        read().unwrap_or(0)
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_go_both_ways() {
        assert_eq!(time("2026-12-22T19:43:01.123Z"), 1_797_968_581_123);
        assert_eq!(day(1_797_968_581_123), "2026-12-22");
        assert_eq!(day(time("2024-02-29T00:00:00Z")), "2024-02-29");
        assert_eq!(time("yesterday"), 0);
    }

    #[test]
    fn only_typed_words_are_left() {
        for (given, left) in [
            ("a <system-reminder>b</system-reminder> c", "a   c"),
            (
                "a <command-name x>b</command-name> <b>c</b>",
                "a   <b>c</b>",
            ),
            ("a <pasted_content id=\"1\">never closed", "a  "),
            ("<system-reminders>kept", "<system-reminders>kept"),
            ("1 < 2 and <agent-message", "1 < 2 and <agent-message"),
        ] {
            assert_eq!(own_words(given), left);
        }
    }

    #[test]
    fn names_lengths_and_errors() {
        assert_eq!(
            slugify("  Café au lait, s'il vous plaît! "),
            "cafe-au-lait-s-il-vous-plai-t"
        );
        assert_eq!(slugify("!!!"), "memory");
        assert_eq!(cut("😀😀😀", 5), "😀😀…");
        assert_eq!(
            error_shape("Cannot open C:\\a\\b.txt at 0x1F, id deadbeef12 line 7"),
            "cannot open # at #, id # line #"
        );
    }
}
