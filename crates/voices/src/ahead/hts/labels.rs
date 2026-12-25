//! **All there is to know of a sound, in one line of text.** The trees of a
//! voice of this kind ask by looking for pieces of text in it, so it has to be
//! written just as it was when the voice was made.
//!
//! The English form is that of H. Zen, "An example of context-dependent label
//! format for HMM-based speech synthesis in English" (2006); the Japanese one
//! that of Open JTalk.

use std::fmt::Write;

use applause_speech::{Phone, Phoneme, Stress};

use super::super::flite;
use super::super::prose::Prose;
use crate::utau::mora;

pub(super) struct Label {
    pub text: String,
    /// From where to where in what is said, counted in sounds: some are
    /// said as two, and some two as one. Nowhere for the silence around it.
    pub span: Option<[f32; 2]>,
    pub vowel: bool,
}

/// A number, or that there is none.
fn or_none(n: usize) -> String {
    match n {
        0 => "xx".into(),
        n => n.min(99).to_string(),
    }
}

pub(super) fn english(phones: &[Phone]) -> Vec<Label> {
    let prose = Prose::of(phones);
    let names: Vec<String> = prose
        .sounds
        .iter()
        .map(|s| match s.syllable {
            None => "pau".into(),
            Some(_) => flite::called(s.what, &flite::plain),
        })
        .collect();
    (0..prose.sounds.len())
        .map(|i| {
            let mut text = around(&names, i);
            one(&prose, &names, i, &mut text).expect("text can be written");
            let inside = (i > 0 && i + 1 < prose.sounds.len()).then_some(i as f32);
            Label {
                text,
                span: inside.map(|i| [i - 1.0, i]),
                vowel: prose.sounds[i].syllable.is_some() && prose.sounds[i].what.is_vowel(),
            }
        })
        .collect()
}

/// The two before, itself and the two after.
fn around(names: &[String], i: usize) -> String {
    let at = |by: isize| {
        let name = i.checked_add_signed(by).and_then(|i| names.get(i));
        name.map_or("xx", String::as_str)
    };
    format!("{}^{}-{}+{}={}", at(-2), at(-1), at(0), at(1), at(2))
}

fn one(prose: &Prose, names: &[String], i: usize, t: &mut String) -> std::fmt::Result {
    let flag = |yes: bool| u8::from(yes);
    let (syllables, words, phrases) = (&prose.syllables, &prose.words, &prose.phrases);
    let stressed = |s: usize| syllables[s].stress != Stress::None;
    let long = |s: usize| syllables[s].sounds.len();
    let about = |s: Option<usize>, by: char| match s {
        Some(s) => format!(
            "{}{by}{}{by}{}",
            flag(stressed(s)),
            flag(syllables[s].accent),
            long(s)
        ),
        None => format!("xx{by}xx{by}xx"),
    };
    let word = |w: Option<usize>| match w {
        Some(w) => format!("{}_{}", words[w].class, words[w].syllables.len()),
        None => "xx_xx".into(),
    };
    let phrase = |p: Option<usize>, by: char| match p {
        Some(p) => format!("{}{by}{}", prose.syllables_of(p).len(), phrases[p].len()),
        None => format!("xx{by}xx"),
    };
    let all = (syllables.len(), words.len(), phrases.len());
    let Some((s, w, p)) = prose.place(i) else {
        // Silence knows only what is on either side of it.
        let before = i.checked_sub(1).and_then(|i| prose.place(i));
        let after = prose.place(i + 1);
        write!(t, "@xx_xx/A:{}", about(before.map(|b| b.0), '_'))?;
        write!(t, "/B:xx-xx-xx@xx-xx&xx-xx#xx-xx$xx-xx!xx-xx;xx-xx|xx")?;
        write!(t, "/C:{}", about(after.map(|a| a.0), '+'))?;
        write!(t, "/D:{}", word(before.map(|b| b.1)))?;
        write!(t, "/E:xx+xx@xx+xx&xx+xx#xx+xx")?;
        write!(t, "/F:{}", word(after.map(|a| a.1)))?;
        write!(t, "/G:{}", phrase(before.map(|b| b.2), '_'))?;
        write!(t, "/H:xx=xx^xx=xx|xx")?;
        write!(t, "/I:{}", phrase(after.map(|a| a.2), '='))?;
        return write!(t, "/J:{}+{}-{}", all.0, all.1, all.2);
    };
    let next = |i: usize, of: usize| (i + 1 < of).then_some(i + 1);
    let its = &syllables[s];
    let place = i - its.sounds.start + 1;
    write!(t, "@{place}_{}", long(s) + 1 - place)?;
    write!(t, "/A:{}", about(s.checked_sub(1), '_'))?;

    write!(t, "/B:{}", about(Some(s), '-'))?;
    let place = s - words[w].syllables.start + 1;
    write!(t, "@{place}-{}", words[w].syllables.len() + 1 - place)?;
    let here = prose.syllables_of(p);
    write!(t, "&{}-{}", s - here.start + 1, here.end - s)?;
    let count =
        |of: std::ops::Range<usize>, what: &dyn Fn(usize) -> bool| of.filter(|&s| what(s)).count();
    let accented = |s: usize| syllables[s].accent;
    let (before, after) = (here.start..s, s + 1..here.end);
    for (mark, what) in [('#', &stressed as &dyn Fn(usize) -> bool), ('$', &accented)] {
        let (before, after) = (count(before.clone(), what), count(after.clone(), what));
        write!(t, "{mark}{before}-{after}")?;
    }
    for (mark, what) in [('!', &stressed as &dyn Fn(usize) -> bool), (';', &accented)] {
        let back = before.clone().rev().position(what).map_or(0, |n| n + 1);
        let on = after.clone().position(what).map_or(0, |n| n + 1);
        write!(t, "{mark}{}-{}", or_none(back), or_none(on))?;
    }
    let vowel = its
        .sounds
        .clone()
        .find(|&i| prose.sounds[i].what.is_vowel());
    write!(t, "|{}", vowel.map_or("novowel", |i| names[i].as_str()))?;

    write!(t, "/C:{}", about(next(s, all.0), '+'))?;
    write!(t, "/D:{}", word(w.checked_sub(1)))?;

    let of = phrases[p].clone();
    let content = |w: usize| words[w].class == "content";
    let (before, after) = (of.start..w, w + 1..of.end);
    write!(t, "/E:{}+{}", words[w].class, words[w].syllables.len())?;
    write!(t, "@{}+{}", w - of.start + 1, of.end - w)?;
    let (back, on) = (
        count(before.clone(), &content),
        count(after.clone(), &content),
    );
    write!(t, "&{back}+{on}")?;
    let back = before.rev().position(content).map_or(0, |n| n + 1);
    let on = { after }.position(content).map_or(0, |n| n + 1);
    write!(t, "#{}+{}", or_none(back), or_none(on))?;
    write!(t, "/F:{}", word(next(w, all.1)))?;

    write!(t, "/G:{}", phrase(p.checked_sub(1), '_'))?;
    write!(t, "/H:{}={}", here.len(), of.len())?;
    let tone = if p + 1 == all.2 { "L-L%" } else { "L-H%" };
    write!(t, "^{}={}|{tone}", p + 1, all.2 - p)?;
    write!(t, "/I:{}", phrase(next(p, all.2), '='))?;
    write!(t, "/J:{}+{}-{}", all.0, all.1, all.2)
}

/// A sound as a Japanese voice has it.
struct Mora {
    /// Of a sound, or "pau".
    name: &'static str,
    span: [f32; 2],
    vowel: bool,
    /// Whether it begins a beat, a word and a breath.
    beat: bool,
    word: bool,
    stressed: bool,
}

const PAUSE: &str = "pau";
const VOWELS: [&str; 5] = ["a", "i", "u", "e", "o"];

fn morae(phones: &[Phone]) -> Vec<Mora> {
    let mut out: Vec<Mora> = Vec::new();
    let (mut i, mut word) = (0, true);
    while i < phones.len() {
        let p = &phones[i];
        if p.what.is_pause() {
            out.push(Mora {
                name: PAUSE,
                span: [i as f32, i as f32 + 1.0],
                vowel: false,
                beat: false,
                word: false,
                stressed: false,
            });
            (i, word) = (i + 1, true);
            continue;
        }
        word |= p.begins & (Phone::WORD | Phone::PHRASE) != 0;
        let mut add = |name, span, vowel, beat, stressed| {
            let word = beat && std::mem::take(&mut word);
            out.push(Mora {
                name,
                span,
                vowel,
                beat,
                word,
                stressed,
            });
        };
        let at = i as f32;
        // The vowel this one goes with, and how many come before that.
        let leads = [2, 1].into_iter().find(|&n| {
            let vowel = phones.get(i + n).is_some_and(|p| p.what.is_vowel());
            vowel && mora::into_vowel(phones, i + n).1 == n
        });
        let vowel = i + leads.unwrap_or(0);
        if let Some(n) = leads {
            let (row, _) = mora::into_vowel(phones, vowel);
            let stressed = phones[vowel].stress == Stress::First;
            // Before an "i" everything is soft, and it is not written.
            let name = roman(row);
            let before_i = matches!(mora::vowel(phones[vowel].what), Some((1, _)));
            let name = match name.strip_suffix('y') {
                Some(hard) if before_i && !hard.is_empty() => hard,
                _ => name,
            };
            add(name, [at, at + n as f32], false, true, stressed);
        }
        if let Some((first, second)) = mora::vowel(phones[vowel].what) {
            let stressed = phones[vowel].stress == Stress::First;
            let from = vowel as f32;
            let end = if second.is_some() {
                from + 0.6
            } else {
                from + 1.0
            };
            add(VOWELS[first], [from, end], true, leads.is_none(), stressed);
            if let Some(second) = second {
                add(VOWELS[second], [end, from + 1.0], true, true, false);
            }
            i = vowel + 1;
            continue;
        }
        match mora::onset(p.what, false) {
            _ if p.what == Phoneme::Q => add("cl", [at, at + 1.0], false, true, false),
            Some(mora::Onset::N) => add("N", [at, at + 1.0], true, true, false),
            Some(mora::Onset::Row(row)) => {
                add(roman(row), [at, at + 0.6], false, true, false);
                add(
                    VOWELS[mora::lent(row)],
                    [at + 0.6, at + 1.0],
                    true,
                    false,
                    false,
                );
            }
            None => add("cl", [at, at + 1.0], false, true, false),
        }
        i += 1;
    }
    out
}

fn roman(row: usize) -> &'static str {
    match mora::ROWS[row].roman {
        "kw" => "k",
        "" => "y",
        name => name,
    }
}

pub(super) fn japanese(phones: &[Phone]) -> Vec<Label> {
    let sounds = morae(phones);
    let last = sounds.len() + 1;
    // With a silence at either end, which has a name of its own.
    let names: Vec<String> = (0..=last)
        .map(|i| match i.checked_sub(1).and_then(|i| sounds.get(i)) {
            Some(m) => m.name.into(),
            None => "sil".into(),
        })
        .collect();
    /// Words, as far as there are such things: so many beats, and at which of
    /// them the voice goes down.
    struct Word {
        breath: usize,
        beats: usize,
        falls: usize,
    }
    let mut words: Vec<Word> = Vec::new();
    // Of each breath, the words.
    let mut breaths: Vec<std::ops::Range<usize>> = Vec::new();
    // Of each sound, its word and which beat of it it is in.
    let mut place: Vec<Option<(usize, usize)>> = vec![None];
    let mut fresh = true;
    for m in &sounds {
        if m.name == PAUSE {
            place.push(None);
            fresh = true;
            continue;
        }
        if fresh {
            breaths.push(words.len()..words.len());
        }
        if fresh || m.word {
            let breath = breaths.len() - 1;
            breaths[breath].end += 1;
            words.push(Word {
                breath,
                beats: 0,
                falls: 0,
            });
            fresh = false;
        }
        let word = words.last_mut().expect("there is one by now");
        word.beats += usize::from(m.beat || word.beats == 0);
        if m.beat && m.stressed && word.falls == 0 {
            word.falls = word.beats;
        }
        let beat = word.beats;
        place.push(Some((words.len() - 1, beat)));
    }
    place.push(None);

    let beats = |of: std::ops::Range<usize>| words[of].iter().map(|w| w.beats).sum::<usize>();
    let word = |w: Option<usize>| {
        let w = &words[w?];
        // One that never goes down does so after its last beat.
        let falls = if w.falls == 0 { w.beats } else { w.falls };
        Some((w.beats.min(49), falls.min(49)))
    };
    let breath = |b: Option<usize>, by: char| match b {
        Some(b) => {
            let of = breaths[b].clone();
            format!("{}{by}{}", of.len().min(49), beats(of).min(99))
        }
        None => format!("xx{by}xx"),
    };
    let write = |i: usize, t: &mut String| -> std::fmt::Result {
        let here = place[i];
        let inside = here.map(|(w, _)| w);
        let its = here.and_then(|(w, beat)| {
            let (beats, falls) = word(Some(w))?;
            let beat = beat.clamp(1, 49);
            Some((beat, beats.max(beat), falls))
        });
        match its {
            Some((beat, beats, falls)) => {
                let off = beat as i32 - falls as i32;
                write!(t, "/A:{off}+{beat}+{}", beats + 1 - beat)?;
            }
            None => write!(t, "/A:xx+xx+xx")?,
        }
        // A noun, for want of knowing better.
        let noun = if here.is_some() { "02" } else { "xx" };
        write!(t, "/B:xx-xx_xx/C:{noun}_xx+xx/D:xx+xx_xx")?;
        let back = (0..i).rev().find_map(|i| place[i]).map(|(w, _)| w);
        let on = (i + 1..place.len()).find_map(|i| place[i]).map(|(w, _)| w);
        let before = match inside {
            Some(w) => w.checked_sub(1),
            None => back,
        };
        let after = match inside {
            Some(w) => (w + 1 < words.len()).then_some(w + 1),
            None => on,
        };
        // Whether they are said in one breath.
        let joined = |other: Option<usize>| match (inside, other) {
            (Some(w), Some(o)) => u8::from(words[w].breath == words[o].breath).to_string(),
            _ => "xx".into(),
        };
        match word(before) {
            Some((beats, falls)) => write!(t, "/E:{beats}_{falls}!0_xx-{}", joined(before))?,
            None => write!(t, "/E:xx_xx!xx_xx-xx")?,
        }
        match inside {
            Some(w) => {
                let (n, falls) = word(inside).unwrap_or((1, 1));
                let of = breaths[words[w].breath].clone();
                let (first, all) = (beats(of.start..w) + 1, beats(of.clone()));
                write!(t, "/F:{n}_{falls}#0_xx@{}_{}", w - of.start + 1, of.end - w)?;
                write!(
                    t,
                    "|{}_{}",
                    first.min(99),
                    (all + 1 - first.min(all)).min(99)
                )?;
            }
            None => write!(t, "/F:xx_xx#xx_xx@xx_xx|xx_xx")?,
        }
        match word(after) {
            Some((beats, falls)) => write!(t, "/G:{beats}_{falls}%0_xx_{}", joined(after))?,
            None => write!(t, "/G:xx_xx%xx_xx_xx")?,
        }
        let in_breath = inside.map(|w| words[w].breath);
        let (back, on) = match in_breath {
            Some(b) => (b.checked_sub(1), (b + 1 < breaths.len()).then_some(b + 1)),
            None => (back.map(|w| words[w].breath), on.map(|w| words[w].breath)),
        };
        write!(t, "/H:{}", breath(back, '_'))?;
        match in_breath {
            Some(b) => {
                let of = breaths[b].clone();
                let (first, all) = (beats(0..of.start) + 1, beats(0..words.len()));
                write!(t, "/I:{}", breath(Some(b), '-'))?;
                write!(t, "@{}+{}", b + 1, breaths.len() - b)?;
                write!(t, "&{}-{}", of.start + 1, words.len() - of.start)?;
                write!(t, "|{}+{}", first.min(199), (all + 1 - first).min(199))?;
            }
            None => write!(t, "/I:xx-xx@xx+xx&xx-xx|xx+xx")?,
        }
        write!(t, "/J:{}", breath(on, '_'))?;
        let all = beats(0..words.len()).min(199);
        write!(
            t,
            "/K:{}+{}-{all}",
            breaths.len().min(19),
            words.len().min(49)
        )
    };
    (0..=last)
        .map(|i| {
            let mut text = around(&names, i);
            write(i, &mut text).expect("text can be written");
            let its = i.checked_sub(1).and_then(|i| sounds.get(i));
            Label {
                text,
                span: its.map(|m| m.span),
                vowel: its.is_some_and(|m| m.vowel),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn english_is_written_as_its_voices_were_taught() {
        let line = applause_speech::say("The captain, and his dog.");
        let all = english(&line.phones);
        let of = |name: &str| {
            let found = all.iter().find(|l| l.text.contains(&format!("-{name}+")));
            found.unwrap_or_else(|| panic!("{name}")).text.as_str()
        };
        assert_eq!(
            of("p"),
            "k^ae-p+t=ax@3_1/A:0_0_2/B:1-1-3@1-2&2-2#0-0$0-1!xx-xx;xx-1|ae/C:0+1+3\
             /D:det_1/E:content+2@2+1&0+0#xx+xx/F:cc_1/G:xx_xx/H:3=2^1=2|L-H%/I:3=3\
             /J:6+5-2"
        );
        assert!(all[0]
            .text
            .starts_with("xx^xx-pau+dh=ax@xx_xx/A:xx_xx_xx/B:xx-"));
        assert!(all[0].text.ends_with("/H:xx=xx^xx=xx|xx/I:3=2/J:6+5-2"));
        assert!(all[0].span.is_none() && all.last().unwrap().span.is_none());
        assert_eq!(all[1].span, Some([0.0, 1.0]));
    }

    #[test]
    fn japanese_is_written_as_its_voices_were_taught() {
        let line = applause_speech::say("こんにちは");
        let all = japanese(&line.phones);
        let names: Vec<&str> = all
            .iter()
            .map(|l| l.text.split(['-', '+']).nth(1).unwrap())
            .collect();
        assert_eq!(
            names,
            ["sil", "k", "o", "N", "n", "i", "ch", "i", "h", "a", "sil"]
        );
        assert_eq!(
            all[4].text,
            "o^N-n+i=ch/A:-2+3+3/B:xx-xx_xx/C:02_xx+xx/D:xx+xx_xx/E:xx_xx!xx_xx-xx\
             /F:5_5#0_xx@1_1|1_5/G:xx_xx%xx_xx_xx/H:xx_xx/I:1-5@1+1&1-1|1+5/J:xx_xx/K:1+1-5"
        );
        assert_eq!(
            all[0].text,
            "xx^xx-sil+k=o/A:xx+xx+xx/B:xx-xx_xx/C:xx_xx+xx/D:xx+xx_xx/E:xx_xx!xx_xx-xx\
             /F:xx_xx#xx_xx@xx_xx|xx_xx/G:5_5%0_xx_xx/H:xx_xx/I:xx-xx@xx+xx&xx-xx|xx+xx\
             /J:1_5/K:1+1-5"
        );
        // Every sound is somewhere, and one after another.
        let spans: Vec<[f32; 2]> = all.iter().filter_map(|l| l.span).collect();
        assert!(spans.windows(2).all(|w| w[0][1] == w[1][0]));
        assert_eq!(spans.last().unwrap()[1], line.phones.len() as f32);
    }

    #[test]
    fn foreign_words_are_fitted_to_japanese_beats() {
        use Phoneme as P;
        let said = |phones: &[P]| {
            let phones: Vec<Phone> = phones.iter().copied().map(Phone::new).collect();
            let all = japanese(&phones);
            let names = all
                .iter()
                .map(|l| l.text.split(['-', '+']).nth(1).unwrap().to_owned());
            let names: Vec<String> = names.collect();
            let spans: Vec<[f32; 2]> = all.iter().filter_map(|l| l.span).collect();
            assert!(spans.windows(2).all(|w| w[0][1] == w[1][0]), "{spans:?}");
            names[1..names.len() - 1].join(" ")
        };
        assert_eq!(said(&[P::S, P::T, P::AA, P::R]), "s u t a r u");
        assert_eq!(said(&[P::M, P::Y, P::UW]), "my u");
        assert_eq!(
            said(&[P::L, P::AY, P::T, P::SIL, P::K, P::IY]),
            "r a i t o pau k i"
        );
        assert_eq!(said(&[P::SIL, P::S, P::IH, P::NG]), "pau s i N");
        assert_eq!(said(&[]), "");
    }
}
