//! Reads how something was said. Deliberately cautious: when unsure, the person is asked.

/// Did they ask for this to last ("from now on", "always"), rather than just once?
pub fn lasting(quote: &str) -> bool {
    const ONCE: &[&str] = &[
        "for now",
        "this time",
        "just once",
        "only once",
        "for today",
        "right now",
        "for the moment",
        "temporarily",
        "this one",
        "in this case",
        "until tomorrow",
        "as a test",
        "for this task",
        "in this file",
        "for this page",
    ];
    const LASTS: &[&str] = &[
        "from now on",
        "always",
        "never",
        "every time",
        "each time",
        "whenever",
        "going forward",
        "in future",
        "in the future",
        "by default",
        "as a rule",
        "permanently",
        "no matter what",
        "i prefer",
        "i like",
        "i hate",
        "i dislike",
        "i don t like",
        "my preference",
        "until i",
        "until my",
        "for all my",
        "in all my",
        "for everything",
        "remember that i",
        "stop doing",
        "siempre",
        "nunca",
        "de ahora en adelante",
        "immer",
        "niemals",
        "ab jetzt",
        "toujours",
        "jamais",
        "désormais",
        "her zaman",
        "asla",
        "bundan sonra",
        "دائما",
        "أبدا",
        "من الآن",
    ];
    let t = simple(quote);
    let any = |list: &[&str]| list.iter().any(|p| t.contains(&format!(" {p} ")));
    any(LASTS) && !any(ONCE)
}

/// Phrases that clearly say Claude got something wrong. Meaning-based matching catches the rest.
pub fn correcting(message: &str) -> bool {
    const PHRASES: &[&str] = &[
        "that s wrong",
        "thats wrong",
        "that is wrong",
        "that s not right",
        "that is not right",
        "that s incorrect",
        "not what i asked",
        "not what i meant",
        "not what i wanted",
        "not what i said",
        "i told you",
        "i already told",
        "i already said",
        "i just said",
        "you misunderstood",
        "you got it wrong",
        "you got that wrong",
        "same mistake",
        "you broke",
        "you deleted the wrong",
        "you forgot",
        "you ignored",
        "you were supposed to",
        "you should have asked",
        "without asking me",
        "stop doing",
        "stop using",
        "stop adding",
        "don t do that",
        "didn t ask for",
        "didn t ask you",
        "undo that",
        "wrong one",
        "wrong file",
        "wrong folder",
        "why did you",
        "you keep",
        "still doesn t work",
        "still not working",
        "still broken",
    ];
    let t = simple(message);
    let opens = [" no ", " nope ", " wrong ", " not like that "]
        .iter()
        .any(|p| t.starts_with(p));
    let polite = [
        " no worries",
        " no problem",
        " no need",
        " no thanks",
        " no rush",
        " no thank",
        " no notes",
        " no complaints",
        " no changes",
        " no idea",
        " no way",
        " no issues",
        " no explanation",
        " no that s all",
        " no that s perfect",
        " no that s fine",
        " no that s great",
        " no that s good",
    ]
    .iter()
    .any(|p| t.starts_with(p));
    (opens && !polite) || PHRASES.iter().any(|p| t.contains(&format!(" {p} ")))
}

/// Lower case, single spaces, punctuation as spaces, with a space at each end.
fn simple(s: &str) -> String {
    let spaced: String = s
        .chars()
        .flat_map(char::to_lowercase)
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect();
    format!(
        " {} ",
        spaced.split_whitespace().collect::<Vec<_>>().join(" ")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_lasting_wishes_from_single_requests() {
        for q in [
            "from now on use tabs in every Go file",
            "never round the totals",
            "keep the draft hidden until my review is done",
            "I prefer short answers",
            "I don't like emojis",
            "bundan sonra kısa yaz",
        ] {
            assert!(lasting(q), "{q}");
        }
        for q in [
            "make this page blue",
            "Sort the imports and tell me what changed.",
            "always use blue, just this time",
            "use tabs in this file",
            "Keep the header short where possible.",
            "warm, hand-drawn poster style",
        ] {
            assert!(!lasting(q), "{q}");
        }
    }

    #[test]
    fn spots_plain_corrections() {
        for m in [
            "No, that's not it",
            "you deleted the wrong folder",
            "Why did you change that?",
            "it's still broken",
        ] {
            assert!(correcting(m), "{m}");
        }
        for m in [
            "no worries, thanks",
            "no, that's all for today",
            "no complaints, it reads well",
            "find mistakes in my essay",
            "add a login page",
            "Note the time",
            "what did you change?",
        ] {
            assert!(!correcting(m), "{m}");
        }
    }
}
