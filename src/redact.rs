//! Finds passwords, keys and card numbers in free text and replaces them.

pub const MARK: &str = "[removed]";

/// Returns the cleaned text and how many secrets were replaced.
pub fn redact(text: &str) -> (String, usize) {
    let mut spans = private_keys(text);
    spans.extend(url_logins(text));
    spans.extend(labelled(text));
    spans.extend(known_shapes(text));
    spans.extend(cards(text));
    spans.sort_unstable();
    let (mut out, mut at, mut count) = (String::with_capacity(text.len()), 0, 0);
    for (start, end) in spans {
        if end <= at {
            continue;
        }
        if start >= at {
            out.push_str(&text[at..start]);
            out.push_str(MARK);
            count += 1;
        }
        at = end;
    }
    out.push_str(&text[at..]);
    (out, count)
}

type Span = (usize, usize);

fn private_keys(text: &str) -> Vec<Span> {
    let (mut found, mut from) = (Vec::new(), 0);
    while let Some(i) = text[from..].find("-----BEGIN ").map(|i| i + from) {
        let head_end = text[i + 11..]
            .find("-----")
            .map_or(text.len(), |e| i + 16 + e);
        from = head_end;
        if text[i..head_end].contains("PRIVATE KEY") {
            let end = text[head_end..].find("-----END ").map_or(text.len(), |e| {
                let tail = head_end + e + 9;
                text[tail..]
                    .find("-----")
                    .map_or(text.len(), |t| tail + t + 5)
            });
            found.push((i, end));
            from = end;
        }
    }
    found
}

/// `https://name:password@host`
fn url_logins(text: &str) -> Vec<Span> {
    let mut found = Vec::new();
    for (i, _) in text.match_indices("://") {
        let start = i + 3;
        let end = text[start..]
            .find(|c: char| c.is_whitespace() || matches!(c, '/' | '"' | '\'' | '<' | '>' | '`'))
            .map_or(text.len(), |e| start + e);
        let host = &text[start..end];
        if let Some(at) = host.rfind('@')
            && let Some(colon) = host[..at].find(':')
            && colon + 1 < at
            && !placeholder(&host[colon + 1..at])
        {
            found.push((start + colon + 1, start + at));
        }
    }
    found
}

const LABELS: &[&str] = &[
    "password",
    "passwd",
    "passphrase",
    "passcode",
    "pwd",
    "secret",
    "secretkey",
    "secretaccesskey",
    "clientsecret",
    "apikey",
    "apitoken",
    "accesskey",
    "accesstoken",
    "authtoken",
    "refreshtoken",
    "privatekey",
    "token",
    "credential",
    "credentials",
    "accountkey",
    "contraseña",
    "passwort",
    "şifre",
    "parola",
    "kennwort",
    "wachtwoord",
    "senha",
    "hasło",
    "пароль",
    "depasse", // mot de passe
];

/// Labels for something a person types, where an ordinary word can be the secret.
const TYPED: &[&str] = &["password", "passwd", "passphrase", "passcode"];

/// `password: ...`, `API_KEY=...`, `the token is ...`
fn labelled(text: &str) -> Vec<Span> {
    let words = words(text);
    let mut found = Vec::new();
    for (n, &(start, end)) in words.iter().enumerate() {
        // Labels may be written "api key", "api_key", "apiKey" or "DB_API_KEY".
        let one = squash(&text[start..end]);
        let two = n
            .checked_sub(1)
            .map(|p| words[p])
            .filter(|p| start - p.1 == 1)
            .map(|p| squash(&text[p.0..end]));
        let is = |w: &str| {
            LABELS
                .iter()
                .any(|l| w == *l || (w.ends_with(l) && *l != "pwd" && l.len() > 4))
        };
        if !is(&one) && !two.as_deref().is_some_and(is) {
            continue;
        }
        let typed = TYPED.iter().any(|l| one.ends_with(l));
        if let Some(span) = value_after(text, end, typed) {
            found.push(span);
        }
    }
    found
}

fn value_after(text: &str, end: usize, typed: bool) -> Option<Span> {
    let mut rest = text[end..].trim_start_matches(['"', '\'', '`', '*']);
    rest = rest.trim_start_matches([' ', '\t']);
    let strict = if let Some(r) = rest.strip_prefix("=>").or_else(|| rest.strip_prefix('=')) {
        rest = r;
        false
    } else if let Some(r) = rest.strip_prefix(':') {
        rest = r;
        false
    } else {
        if let Some(r) = ["is:", "is :", "was:"]
            .iter()
            .find_map(|p| rest.strip_prefix(p))
        {
            rest = r;
            false
        } else if let Some(r) = ["is ", "was "].iter().find_map(|p| rest.strip_prefix(p)) {
            rest = r;
            true
        } else {
            return typed.then(|| bare(text, end)).flatten();
        }
    };
    rest = rest.trim_start_matches(['*', ' ', '\t']);
    let start = text.len() - rest.len();
    if let Some(q) = rest
        .chars()
        .next()
        .filter(|c| matches!(c, '"' | '\'' | '`' | '“'))
    {
        let inner = &rest[q.len_utf8()..];
        let close = if q == '“' { '”' } else { q };
        let len = inner.find([close, '\n']).unwrap_or(inner.len());
        let value = &inner[..len];
        let from = start + q.len_utf8();
        return (value.chars().count() >= 4 && !placeholder(value)).then_some((from, from + len));
    }
    let len = rest
        .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '`' | '<' | '>'))
        .unwrap_or(rest.len());
    let value = rest[..len].trim_end_matches(['.', ',', ';', ')', ']', '}', ':', '*']);
    let mixed = value.chars().any(|c| !c.is_alphabetic());
    let size = value.chars().count();
    let secret = if strict {
        // "my password is sunshine", but not "the password is stored in the vault"
        let last = rest[value.len()..].trim_start_matches(['.', ',', ';', '!']);
        let ends =
            last.is_empty() || last.len() < rest.len() - value.len() || last.starts_with('\n');
        (size >= 5 && mixed && !value.contains('/'))
            || (typed && size >= 6 && ends && !ordinary(value) && !describes(value))
    } else {
        size >= 4 && (mixed || (size >= 6 && !ordinary(value)))
    };
    (secret && !placeholder(value) && value != "[removed").then_some((start, start + value.len()))
}

/// `password hunter2`: only when it cannot be an ordinary word.
fn bare(text: &str, end: usize) -> Option<Span> {
    let rest = text[end..].strip_prefix(' ')?;
    let value = rest[..rest.find(char::is_whitespace).unwrap_or(rest.len())]
        .trim_end_matches(['.', ',', ';', ')', ':', '!', '?']);
    let has = |f: fn(char) -> bool| value.chars().any(f);
    (value.chars().count() >= 6
        && has(char::is_alphabetic)
        && has(|c| c.is_ascii_digit())
        && !value.contains(['/', '\\', '=', '('])
        && !placeholder(value))
    .then_some((end + 1, end + 1 + value.len()))
}

/// "The password is visible": words that say something about a password.
fn describes(value: &str) -> bool {
    const SAYS: &[&str] = &[
        "wrong",
        "empty",
        "secret",
        "public",
        "private",
        "visible",
        "strong",
        "secure",
        "simple",
        "different",
        "unique",
        "random",
        "longer",
        "shorter",
        "better",
        "working",
        "safely",
        "there",
        "again",
        "enough",
        "mandatory",
        "necessary",
        "sensitive",
        "outdated",
    ];
    let v = value.to_lowercase();
    SAYS.contains(&v.as_str())
        || ["ed", "ing", "able", "ible", "ly"]
            .iter()
            .any(|e| v.ends_with(e))
}

/// Words that commonly follow "password:" in ordinary advice.
fn ordinary(value: &str) -> bool {
    const PLAIN: &[&str] = &[
        "always",
        "budget",
        "changed",
        "correct",
        "disabled",
        "enabled",
        "encrypted",
        "expired",
        "hashed",
        "hidden",
        "incorrect",
        "invalid",
        "manager",
        "missing",
        "needed",
        "optional",
        "please",
        "protected",
        "provided",
        "required",
        "reset",
        "should",
        "stored",
        "string",
        "undefined",
        "unknown",
        "number",
        "boolean",
        "remove",
        "rotate",
        "removed",
        "prompt",
        "tokens",
        "redacted",
    ];
    PLAIN.contains(&value.to_lowercase().as_str())
}

fn placeholder(value: &str) -> bool {
    let v = value.to_lowercase();
    let same = v
        .chars()
        .all(|c| matches!(c, '*' | '.' | 'x' | '•' | '-' | '_' | '…'));
    same || v.starts_with(['$', '%', '<', '{', '['])
        || v.contains("process.env")
        || v.contains("os.environ")
        || v.contains("getenv")
        || v.contains("example")
        || v.contains("your_")
        || v.contains("your-")
        || v.starts_with("changeme")
        || v.contains("${")
        || v.ends_with("()")
}

/// Keys that can be recognised by how they look, wherever they appear.
fn known_shapes(text: &str) -> Vec<Span> {
    const SHAPES: &[(&str, usize)] = &[
        ("sk-", 20),
        ("sk_live_", 16),
        ("sk_test_", 16),
        ("rk_live_", 16),
        ("whsec_", 16),
        ("ghp_", 30),
        ("gho_", 30),
        ("ghu_", 30),
        ("ghs_", 30),
        ("ghr_", 30),
        ("github_pat_", 30),
        ("glpat-", 16),
        ("xoxb-", 12),
        ("xoxp-", 12),
        ("xoxa-", 12),
        ("xoxs-", 12),
        ("xapp-", 12),
        ("AKIA", 20),
        ("ASIA", 20),
        ("AIza", 34),
        ("ya29.", 20),
        ("npm_", 30),
        ("hf_", 25),
        ("pypi-", 30),
        ("SG.", 40),
        ("dop_v1_", 40),
        ("gsk_", 30),
        ("r8_", 30),
        ("shpat_", 30),
        ("sbp_", 30),
        ("figd_", 30),
        ("lin_api_", 30),
        ("ntn_", 30),
        ("dckr_pat_", 20),
        ("sq0", 25),
        ("AGE-SECRET-KEY-", 50),
    ];
    let keyish = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.');
    let (mut found, mut at, mut after_bearer) = (Vec::new(), 0, false);
    while at < text.len() {
        let len = text[at..]
            .find(|c: char| !keyish(c))
            .unwrap_or(text.len() - at);
        if len == 0 {
            at += text[at..].chars().next().map_or(1, char::len_utf8);
            continue;
        }
        let token = text[at..at + len].trim_end_matches('.');
        let jwt = token.starts_with("eyJ") && token.len() > 40 && token.matches('.').count() >= 2;
        let shaped = SHAPES.iter().any(|(p, n)| {
            token.starts_with(p) && token.len() >= *n && token.chars().any(|c| c.is_ascii_digit())
        });
        if jwt || shaped || (after_bearer && token.len() >= 16) || random_looking(token) {
            found.push((at, at + token.len()));
        }
        after_bearer = token.eq_ignore_ascii_case("bearer")
            || token.eq_ignore_ascii_case("basic") && text[at + len..].starts_with(' ');
        at += len;
    }
    found
}

/// Long, unbroken, evenly mixed letters and digits. Plain hex is left alone: it is usually a file or version ID.
fn random_looking(token: &str) -> bool {
    if token.len() < 32 || token.contains(['-', '.']) || token.matches('_').count() > 2 {
        return false;
    }
    let has = |f: fn(&char) -> bool| token.chars().filter(f).count() >= 4;
    if !(has(char::is_ascii_uppercase)
        && has(char::is_ascii_lowercase)
        && has(char::is_ascii_digit))
    {
        return false;
    }
    let mut counts = [0u32; 128];
    token
        .bytes()
        .for_each(|b| counts[usize::from(b & 127)] += 1);
    let n = f64::from(u32::try_from(token.len()).unwrap_or(u32::MAX));
    let entropy: f64 = counts
        .iter()
        .filter(|c| **c > 0)
        .map(|c| f64::from(*c) / n)
        .map(|p| -p * p.log2())
        .sum();
    entropy > 4.0
}

/// 15 and 16 digit payment card numbers that pass the standard checksum.
fn cards(text: &str) -> Vec<Span> {
    let b = text.as_bytes();
    let (mut found, mut i) = (Vec::new(), 0);
    while i < b.len() {
        if !b[i].is_ascii_digit()
            || (i > 0
                && (b[i - 1].is_ascii_alphanumeric() || matches!(b[i - 1], b'.' | b'-' | b'_')))
        {
            i += 1;
            continue;
        }
        let (mut j, mut end, mut digits) = (i, i, Vec::new());
        while j < b.len()
            && (b[j].is_ascii_digit()
                || (matches!(b[j], b' ' | b'-')
                    && j == end
                    && b.get(j + 1).is_some_and(u8::is_ascii_digit)))
        {
            if b[j].is_ascii_digit() {
                digits.push(u32::from(b[j] - b'0'));
                end = j + 1;
            }
            j += 1;
        }
        let sum: u32 = digits
            .iter()
            .rev()
            .enumerate()
            .map(|(n, d)| {
                if n % 2 == 1 {
                    if d * 2 > 9 { d * 2 - 9 } else { d * 2 }
                } else {
                    *d
                }
            })
            .sum();
        if matches!(digits.len(), 15 | 16)
            && (3..=6).contains(&digits[0])
            && sum.is_multiple_of(10)
            && !b.get(end).is_some_and(u8::is_ascii_alphanumeric)
        {
            found.push((i, end));
        }
        i = end.max(i + 1);
    }
    found
}

fn words(text: &str) -> Vec<Span> {
    let (mut out, mut start) = (Vec::new(), None);
    for (i, c) in text.char_indices() {
        let inside = c.is_alphanumeric() || c == '_';
        match (inside, start) {
            (true, None) => start = Some(i),
            (false, Some(s)) => {
                out.push((s, i));
                start = None;
            }
            _ => {}
        }
    }
    out.extend(start.map(|s| (s, text.len())));
    out
}

fn squash(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removes_secrets_and_keeps_the_rest() {
        let j = "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U";
        for (text, secret) in [
            ("the shop password: hunter2hunter2 ok", "hunter2hunter2"),
            ("password: correcthorse", "correcthorse"),
            ("DB_PASSWORD=pa55w0rd!", "pa55w0rd!"),
            ("my password is Tr0ub4dor&3.", "Tr0ub4dor&3"),
            ("passphrase: \"four words in here\"", "four words in here"),
            ("\"apiKey\": \"abc123def456\"", "abc123def456"),
            ("**API key:** zx81-basic-9000", "zx81-basic-9000"),
            (
                "export AWS_SECRET_ACCESS_KEY=wJalrXUtnFEMI/K7MDENG/bPxRfiCYzz",
                "wJalrXUtnFEMI/K7MDENG/bPxRfiCYzz",
            ),
            ("use AKIAIOSFODNN7ABCDEFG now", "AKIAIOSFODNN7ABCDEFG"),
            (
                "ghp_abcdefghijklmnopqrstuvwxyz0123456789",
                "ghp_abcdefghijklmnopqrstuvwxyz0123456789",
            ),
            (
                "Authorization: Bearer abcdefghijklmnop1234",
                "abcdefghijklmnop1234",
            ),
            ("postgres://bob:s3cret@db.local/x", "s3cret"),
            (j, j),
            ("card 4111 1111 1111 1111 thanks", "4111 1111 1111 1111"),
            ("şifre: gizli1234", "gizli1234"),
            ("mot de passe : soleil42", "soleil42"),
            ("my password is letmein", "letmein"),
            ("the wifi password is sunshine, tell them", "sunshine"),
            ("password is: hunter2", "hunter2"),
            ("log in with password hunter2 please", "hunter2"),
            ("Пароль: zima2024", "zima2024"),
            (
                "use dckr_pat_abcdefghij0123456789xyz",
                "dckr_pat_abcdefghij0123456789xyz",
            ),
            (
                "token Zk3vQ9xT7bLm2RwYc8NpHd5JsGf4Aa1Ee6",
                "Zk3vQ9xT7bLm2RwYc8NpHd5JsGf4Aa1Ee6",
            ),
        ] {
            let (out, n) = redact(text);
            assert!(
                n >= 1 && !out.contains(secret) && out.contains(MARK),
                "{text} -> {out}"
            );
        }
        let (key, n) =
            redact("a -----BEGIN RSA PRIVATE KEY-----\nMIIE\n-----END RSA PRIVATE KEY----- b");
        assert_eq!((key.as_str(), n), ("a [removed] b", 1));
        assert_eq!(
            redact("x -----BEGIN PRIVATE KEY-----\nMIIE cut off").0,
            "x [removed]"
        );
    }

    #[test]
    fn leaves_ordinary_text_alone() {
        for text in [
            "Never store the password: ask the user for it",
            "The password is required",
            "password: required",
            "The password is visible.",
            "the password is stored in the vault",
            "The password is encrypted, so leave it",
            "my password is wrong",
            "the password field is empty",
            "count the token savings",
            "token budget: 1500",
            "API_KEY=$MY_KEY",
            "api_key: <your key>",
            "password=process.env.DB_PASS",
            "secret: ********",
            "commit 3f786850e387550fdab836ed7e6dc881de23001b",
            "session 0a1b2c3d-1111-4222-8333-444455556666",
            "at 1797970717732 ms",
            "https://github.com/example/project",
            "C:/dev/projects/shop/src/index.mjs",
            "Port 4100 and 5173",
            "naïve café 🙂 日本語",
            "the token is refreshed daily",
            "weekly-report-no-rounded-figures",
            "call +1 415 555 0132",
        ] {
            assert_eq!(redact(text), (text.to_string(), 0), "{text}");
        }
    }

    #[test]
    fn cleaning_twice_changes_nothing_more() {
        let once = redact(
            "password: hunter2hunter2, key sk-abcdefghijklmnop123456 and https://a:b1c2@h.io",
        )
        .0;
        assert_eq!(redact(&once), (once.clone(), 0));
    }
}
