// SPDX-License-Identifier: AGPL-3.0-or-later
//! `Uncensor.kt`: blossom shows lyrics as sung. A word masked with asterisks ("f**k") whose letters fit a known one
//! becomes that word, keeping its case; a word that is only asterisks says nothing and stays.

use crate::Lyrics;
use crate::line::{LyricLine, len16};

const WORDS: &str = "fuck fucking fuckin fucked fucker fuckers fucks motherfucker motherfuckers motherfuckin motherfucking \
    shit shits shitty bullshit nigga niggas nigger niggers bitch bitches bitchin ass asses asshole assholes \
    damn goddamn dick dicks pussy pussies hoe hoes cunt cunts cock cocks whore whores slut sluts \
    fag fags faggot faggots bastard bastards piss pissed tits titties hell dyke dykes retard retarded";

impl Lyrics {
    pub(crate) fn uncensored(mut self) -> Self {
        self.lines.iter_mut().for_each(line);
        self
    }
}

fn line(line: &mut LyricLine) {
    if let Some(answer) = &mut line.background {
        self::line(answer);
    }
    if !line.text.contains('*') {
        return;
    }
    line.text = uncensor(&line.text);
    for word in &mut line.words {
        let text = uncensor(&word.text);
        // Masks keep the word's length, so the syllables still fit; if not, they go rather than land in the wrong place.
        if len16(&text) != len16(&word.text) {
            word.syllables.clear();
        }
        word.text = text;
    }
}

pub fn uncensor(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while !rest.is_empty() {
        let part = |c: char| c.is_alphabetic() || c == '*';
        let end = rest.find(|c| !part(c)).unwrap_or(rest.len());
        let (masked, after) = rest.split_at(end);
        out.push_str(&unmask(masked).unwrap_or_else(|| masked.to_owned()));
        let end = after.find(part).unwrap_or(after.len());
        out.push_str(&after[..end]);
        rest = &after[end..];
    }
    out
}

fn unmask(masked: &str) -> Option<String> {
    let letters = || masked.chars().filter(|c| *c != '*');
    if !masked.contains('*') || letters().next().is_none() {
        return None;
    }
    let lower = masked.to_lowercase();
    let fits = |word: &&str| word.len() == lower.chars().count() && word.chars().zip(lower.chars()).all(|(w, m)| m == '*' || m == w);
    let word = WORDS.split_whitespace().find(fits)?;
    Some(if letters().count() > 1 && letters().all(char::is_uppercase) {
        word.to_uppercase()
    } else if masked.starts_with(char::is_uppercase) {
        word[..1].to_uppercase() + &word[1..]
    } else {
        word.to_owned()
    })
}

/// `UncensorTest.kt`.
#[cfg(test)]
mod tests {
    use super::uncensor;

    #[test]
    fn restores_masked_words() {
        assert_eq!(uncensor("What the f**k, my n***a"), "What the fuck, my nigga");
        assert_eq!(uncensor("S**t, B***H, m********kin' a**hole"), "Shit, BITCH, motherfuckin' asshole");
        assert_eq!(uncensor("he's f***ing up"), "he's fucking up");
    }

    #[test]
    fn leaves_what_it_cannot_know() {
        for text in ["**** that", "a*b stays", "no stars here"] {
            assert_eq!(uncensor(text), text);
        }
    }
}
