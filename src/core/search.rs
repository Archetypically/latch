//! Search as you type: which names fit what someone typed, and how well.
//! Every list the windows can search uses it.
//!
//! A name fits by its letters first (the start, any of its words, initials,
//! a part), then loosely: letters left out (`ftstps` finds Footsteps) or a
//! slip of the finger (`ovrewatch`).

/// How well a name fits, best first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Fit {
    Exact,
    Start,
    Words,
    Initials,
    Part,
    /// Only with letters left out or wrong; a higher number fits worse.
    Loose(usize),
}

impl Fit {
    pub const fn is_loose(self) -> bool {
        matches!(self, Self::Loose(_))
    }
}

/// What someone typed, taken apart once. A blank one fits every name.
pub struct Query {
    words: Vec<String>,
    run_on: String,
}

impl Query {
    pub fn new(typed: &str) -> Self {
        let words = words(typed);
        Self {
            run_on: words.concat(),
            words,
        }
    }

    /// How well `name` fits, or `None`.
    pub fn fit(&self, name: &str) -> Option<Fit> {
        if self.words.is_empty() {
            return Some(Fit::Exact);
        }
        let words = words(name);
        let run_on = words.concat();
        let initials: String = words.iter().filter_map(|w| w.chars().next()).collect();
        if run_on == self.run_on {
            Some(Fit::Exact)
        } else if run_on.starts_with(&self.run_on) {
            Some(Fit::Start)
        } else if self.words.iter().all(|typed| starts_word(typed, &words)) {
            Some(Fit::Words)
        } else if self.run_on.len() > 1 && initials.starts_with(&self.run_on) {
            Some(Fit::Initials)
        } else if run_on.contains(&self.run_on) {
            Some(Fit::Part)
        } else {
            self.loosely(&words).map(Fit::Loose)
        }
    }

    /// What it takes to read the typed text into `words`, as one run of
    /// letters or word by word, whichever takes less.
    fn loosely(&self, words: &[String]) -> Option<usize> {
        // The name from each of its words on, so that a typed word can run
        // over a space.
        let tails: Vec<Vec<char>> = (0..words.len())
            .map(|at| words[at..].concat().chars().collect())
            .collect();
        let cost = |typed: &str| {
            let typed: Vec<char> = typed.chars().collect();
            // Hardly anyone gets the first letter wrong, and without it too
            // much fits.
            tails
                .iter()
                .filter(|tail| tail.first() == typed.first())
                .flat_map(|tail| [left_out(&typed, tail), slips(&typed, tail)])
                .flatten()
                .min()
        };
        let by_word = self
            .words
            .iter()
            .map(|typed| {
                if starts_word(typed, words) {
                    Some(0)
                } else {
                    cost(typed)
                }
            })
            .sum();
        [cost(&self.run_on), by_word].into_iter().flatten().min()
    }
}

/// The indices of the items that fit `query`, best first, with how well. Ties
/// keep the items' own order.
pub fn matches<T>(
    query: &Query,
    items: &[T],
    fit: impl Fn(&Query, &T) -> Option<Fit>,
) -> Vec<(Fit, usize)> {
    let mut fits: Vec<(Fit, usize)> = items
        .iter()
        .enumerate()
        .filter_map(|(index, item)| Some((fit(query, item)?, index)))
        .collect();
    fits.sort_unstable();
    fits
}

/// Whether one of `words` starts with `typed`, or has the same number:
/// "diablo 4" finds Diablo IV, "witch 3" The Witcher 3.
fn starts_word(typed: &str, words: &[String]) -> bool {
    words.iter().any(|word| {
        word.starts_with(typed) || number(word).is_some_and(|n| Some(n) == number(typed))
    })
}

/// How many letters `typed` leaves out of the start of `name`. No more may be
/// missing than typed, plus two: beyond that nearly every long name fits.
fn left_out(typed: &[char], name: &[char]) -> Option<usize> {
    let mut end = 0;
    for letter in typed {
        end += name[end..].iter().position(|c| c == letter)? + 1;
    }
    let missing = end - typed.len();
    (missing <= typed.len() + 2).then_some(missing)
}

/// What the wrong, extra, missing and swapped letters cost that turn `typed`
/// into the start of `name`: one is fine from four letters on, two from eight.
fn slips(typed: &[char], name: &[char]) -> Option<usize> {
    /// One slip counts like this many letters left out.
    const SLIP: usize = 3;
    let allowed = match typed.len() {
        0..4 => return None,
        4..8 => 1,
        _ => 2,
    };
    let name = &name[..name.len().min(typed.len() + allowed)];
    // Edit distance, with a swap of two neighbors as one edit. Each row holds
    // the distance from the letters typed so far to every start of `name`.
    let mut before: Vec<usize> = Vec::new();
    let mut last: Vec<usize> = (0..=name.len()).collect();
    for (i, letter) in typed.iter().enumerate() {
        let mut row = vec![i + 1];
        for (j, other) in name.iter().enumerate() {
            let mut edits = (last[j] + usize::from(letter != other))
                .min(last[j + 1] + 1)
                .min(row[j] + 1);
            if i > 0 && j > 0 && *letter == name[j - 1] && typed[i - 1] == *other {
                edits = edits.min(before[j - 1] + 1);
            }
            row.push(edits);
        }
        before = std::mem::replace(&mut last, row);
    }
    let edits = last.into_iter().min()?;
    (edits <= allowed).then_some(edits * SLIP)
}

/// Lowercase words, accents and punctuation dropped: `Ragnarök` can be typed
/// `ragnarok`, and `Baldur's` `baldurs`.
fn words(text: &str) -> Vec<String> {
    let plain: String = text
        .chars()
        .filter(|c| !matches!(c, '\'' | '’'))
        .flat_map(char::to_lowercase)
        .map(plain)
        .collect();
    plain
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect()
}

const fn plain(c: char) -> char {
    match c {
        'à'..='å' | 'ā' => 'a',
        'ç' | 'č' => 'c',
        'è'..='ë' | 'ē' | 'ę' => 'e',
        'ì'..='ï' | 'ī' => 'i',
        'ñ' | 'ń' => 'n',
        'ò'..='ö' | 'ø' | 'ō' => 'o',
        'š' | 'ś' => 's',
        'ù'..='ü' | 'ū' => 'u',
        'ý' | 'ÿ' => 'y',
        'ž' | 'ż' | 'ź' => 'z',
        c => c,
    }
}

/// `4` and `iv` are both 4.
fn number(word: &str) -> Option<u32> {
    const ROMAN: [&str; 16] = [
        "i", "ii", "iii", "iv", "v", "vi", "vii", "viii", "ix", "x", "xi", "xii", "xiii", "xiv",
        "xv", "xvi",
    ];
    word.parse().ok().or_else(|| {
        let at = ROMAN.iter().position(|&roman| roman == word)?;
        u32::try_from(at + 1).ok()
    })
}
