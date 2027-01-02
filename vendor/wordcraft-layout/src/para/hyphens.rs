//! TagCraft: where words may be broken in the languages WordCraft has no rules for (it breaks their
//! words as English ones). Most follow the patterns TeX uses (`vendor/hyphenation`); a few, whose
//! patterns have a licence TagCraft can't take in or none, follow their syllables ([`Syllables`]).

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};
use wordcraft_proof::ProofLang;

macro_rules! tex {
    ($name:literal) => {
        include_str!(concat!("../../../hyphenation/hyph-", $name, ".tex"))
    };
}

/// The TeX pattern file of a language, by its primary subtag. `cyrillic`: the word is in that script.
fn file(language: &str, cyrillic: bool) -> Option<&'static str> {
    Some(match language {
        "af" => tex!("af"),
        "be" => tex!("be"),
        "bs" | "sh" | "sr" | "cnr" if cyrillic => tex!("sh-cyrl"),
        "bs" | "sh" | "sr" | "cnr" => tex!("sh-latn"),
        "ca" => tex!("ca"),
        "cy" => tex!("cy"),
        "da" => tex!("da"),
        "el" => tex!("el-monoton"),
        "eo" => tex!("eo"),
        "es" | "ast" => tex!("es"),
        "et" => tex!("et"),
        "eu" => tex!("eu"),
        "fi" => tex!("fi"),
        "fr" => tex!("fr"),
        "fur" => tex!("fur"),
        "ga" => tex!("ga"),
        "gl" => tex!("gl"),
        "grc" => tex!("grc"),
        "hr" => tex!("hr"),
        "hsb" | "dsb" => tex!("hsb"),
        "hu" => tex!("hu"),
        "ia" => tex!("ia"),
        "is" => tex!("is"),
        "ka" => tex!("ka"),
        "kk" => tex!("kk"),
        "ku" | "kmr" => tex!("kmr"),
        "la" => tex!("la"),
        "lt" => tex!("lt"),
        "mn" => tex!("mn-cyrl"),
        "nb" | "nn" | "no" => tex!("no"),
        "nl" | "fy" => tex!("nl"),
        "oc" => tex!("oc"),
        "pms" => tex!("pms"),
        "rm" => tex!("rm"),
        "sk" => tex!("sk"),
        "sl" => tex!("sl"),
        "sq" => tex!("sq"),
        "sv" => tex!("sv"),
        "tk" => tex!("tk"),
        "uk" => tex!("uk"),
        _ => return None,
    })
}

/// A language whose words break between syllables: before the last consonant between two vowels, or
/// before the last two where they start a syllable together (`tr`, `pl`).
struct Syllables {
    vowels: &'static str,
    /// Letters written together for one sound.
    pairs: &'static [&'static str],
    /// The pairs that are a vowel.
    vowel_pairs: &'static [&'static str],
    /// Consonants that are a syllable's middle between two others (`prst`).
    ringing: &'static str,
    /// Consonants another one goes before in one syllable, and those that go before them.
    second: &'static str,
    first: &'static str,
}

const NONE: Syllables = Syllables { vowels: "", pairs: &[], vowel_pairs: &[], ringing: "", second: "rl", first: "bcdfghkptv" };

fn syllables(language: &str) -> Option<&'static Syllables> {
    static CZECH: Syllables = Syllables { vowels: "aáeéěiíoóuúůyý", pairs: &["ch"], vowel_pairs: &["ou", "au", "eu"], ringing: "rl", second: "rlř", ..NONE };
    static ARMENIAN: Syllables = Syllables { vowels: "աեէըիոօև", vowel_pairs: &["ու"], second: "", first: "", ..NONE };
    static INDONESIAN: Syllables = Syllables { vowels: "aeiou", pairs: &["kh", "ng", "ny", "sy"], ..NONE };
    static LATVIAN: Syllables = Syllables { vowels: "aāeēiīoōuū", pairs: &["dz", "dž"], ..NONE };
    static MACEDONIAN: Syllables = Syllables { vowels: "аеиоуѐѝ", ringing: "р", second: "рл", first: "бвгдкптфхц", ..NONE };
    static ROMANIAN: Syllables = Syllables { vowels: "aăâeiîou", pairs: &["ch", "gh"], ..NONE };
    Some(match language {
        "cs" => &CZECH,
        "hy" => &ARMENIAN,
        "id" | "ms" => &INDONESIAN,
        "lv" => &LATVIAN,
        "mk" => &MACEDONIAN,
        "ro" | "mo" => &ROMANIAN,
        _ => return None,
    })
}

impl Syllables {
    /// The places in `word`, lower case letters, before which a syllable starts.
    fn points(&self, word: &[char]) -> Vec<usize> {
        // its sounds: where each starts, its first letter when it is a single one, whether it is a vowel
        let mut sounds: Vec<(usize, Option<char>, bool)> = Vec::with_capacity(word.len());
        let mut at = 0;
        while let Some(&c) = word.get(at) {
            let pair: String = word.iter().skip(at).take(2).collect();
            if self.vowel_pairs.contains(&pair.as_str()) || self.pairs.contains(&pair.as_str()) {
                sounds.push((at, None, self.vowel_pairs.contains(&pair.as_str())));
                at += 2;
            } else {
                sounds.push((at, Some(c), self.vowels.contains(c)));
                at += 1;
            }
        }
        for k in 1..sounds.len().saturating_sub(1) {
            let alone = !sounds[k - 1].2 && !sounds[k + 1].2;
            sounds[k].2 |= alone && sounds[k].1.is_some_and(|c| self.ringing.contains(c));
        }
        let vowels: Vec<usize> = (0..sounds.len()).filter(|k| sounds[*k].2).collect();
        let mut out = Vec::new();
        for (a, b) in vowels.iter().zip(vowels.iter().skip(1)) {
            let between = b - a - 1;
            if between == 0 {
                continue;
            }
            let is = |k: usize, of: &str| sounds[k].1.is_some_and(|c| of.contains(c));
            let two = between > 1 && is(b - 1, self.second) && is(b - 2, self.first);
            out.push(sounds[b - if two { 2 } else { 1 }].0);
        }
        out
    }
}

/// A language's patterns with the fewest letters its file leaves before and after a hyphen.
/// (WordCraft's own `Patterns` has room for 61 letters; Ancient Greek, with its accents, has 159.)
struct Rules {
    /// The letters of a pattern, a point at a word's end, and the number at each place between them.
    patterns: HashMap<Box<[char]>, Box<[u8]>>,
    longest: usize,
    letters: HashSet<char>,
    /// Words the file breaks itself, and where.
    words: HashMap<String, Vec<usize>>,
    left: usize,
    right: usize,
}

/// A pattern file without its shorthands: Esperanto's names the endings of its words once
/// (`\\def\\ver#1{#1as. #1i.}`) and uses them for many words (`\\ver{1a2d}`).
fn written_out(text: &str) -> String {
    let Some((head, rest)) = text.split_once("\\patterns{") else { return text.to_string() };
    let mut short: Vec<(String, String)> = Vec::new();
    for line in head.lines() {
        let Some((name, body)) = line.split_once("def\\").and_then(|(_, d)| d.split_once("#1{")) else { continue };
        let body = written(body.strip_suffix('}').unwrap_or(body), &short);
        short.push((format!("\\{name}{{"), body));
    }
    if short.is_empty() { text.to_string() } else { format!("{head}\\patterns{{{}", written(rest, &short)) }
}

fn written(text: &str, short: &[(String, String)]) -> String {
    let mut text = text.to_string();
    for (name, body) in short {
        let mut parts = text.split(name.as_str());
        let mut out = parts.next().unwrap_or("").to_string();
        for part in parts {
            let (word, after) = part.split_once('}').unwrap_or((part, ""));
            out.push_str(&body.replace("#1", word));
            out.push_str(after);
        }
        text = out;
    }
    text
}

impl Rules {
    fn read(text: &str) -> Rules {
        let head = text.split_once("typesetting:").map_or("", |(_, rest)| rest);
        let least = |side: &str| {
            let value = head.lines().take(4).find_map(|l| l.trim_start_matches(['%', ' ']).strip_prefix(side))?;
            value.split_whitespace().next()?.parse::<usize>().ok()
        };
        let plain: String = text.lines().map(|l| l.split('%').next().unwrap_or("")).flat_map(|l| [l, "\n"]).collect();
        let plain = written_out(&plain);
        let block = |name: &str| plain.split_once(name).and_then(|(_, rest)| rest.split_once('}')).map_or("", |(inside, _)| inside);
        let mut patterns = HashMap::new();
        for pattern in block("\\patterns{").split_whitespace() {
            let (mut letters, mut numbers) = (Vec::new(), vec![0u8]);
            for c in pattern.chars() {
                match (c.to_digit(10), numbers.last_mut()) {
                    (Some(d), Some(last)) => *last = d as u8,
                    _ => {
                        letters.push(c);
                        numbers.push(0);
                    }
                }
            }
            patterns.insert(letters.into_boxed_slice(), numbers.into_boxed_slice());
        }
        let words = block("\\hyphenation{").split_whitespace().map(|word| {
            let mut at = 0;
            let ends = word.split('-').map(|part| {
                at += part.chars().count();
                at
            });
            let mut points: Vec<usize> = ends.collect();
            points.pop();
            (word.replace('-', "").to_lowercase(), points)
        });
        Rules {
            words: words.collect(),
            longest: patterns.keys().map(|k| k.len()).max().unwrap_or(0),
            letters: patterns.keys().flat_map(|k| k.iter().copied()).collect(),
            patterns,
            left: least("left:").unwrap_or(2).max(2),
            right: least("right:").unwrap_or(2).max(2),
        }
    }

    /// The places in `word`, lower case letters, before which a hyphen may stand.
    fn points(&self, word: &[char]) -> Vec<usize> {
        if let Some(points) = self.words.get(&word.iter().collect::<String>()) {
            return points.clone();
        }
        // a letter with an accent the file doesn't have counts as the one without
        let known = |c: &char| if self.letters.contains(c) { *c } else { plain(*c) };
        let letters: Vec<char> = ['.'].into_iter().chain(word.iter().map(known)).chain(['.']).collect();
        let mut numbers = vec![0u8; letters.len() + 1];
        for start in 0..letters.len() {
            for end in start + 1..=letters.len().min(start + self.longest) {
                let Some(found) = self.patterns.get(&letters[start..end]) else { continue };
                for (number, n) in numbers[start..].iter_mut().zip(found) {
                    *number = (*number).max(*n);
                }
            }
        }
        (1..word.len()).filter(|i| numbers[i + 1] % 2 == 1).collect()
    }
}

fn rules(text: &'static str) -> Arc<Rules> {
    static READ: OnceLock<Mutex<HashMap<usize, Arc<Rules>>>> = OnceLock::new();
    let mut read = READ.get_or_init(Mutex::default).lock().unwrap_or_else(|e| e.into_inner());
    read.entry(text.as_ptr() as usize)
        .or_insert_with(|| Arc::new(Rules::read(text)))
        .clone()
}

/// The primary subtag of a language WordCraft would break as English.
fn language(lang: &ProofLang) -> Option<&str> {
    Some(match lang {
        ProofLang::Cs => "cs",
        ProofLang::Hr => "hr",
        ProofLang::Id => "id",
        ProofLang::Es | ProofLang::EsMx | ProofLang::Es419 | ProofLang::EsUy => "es",
        ProofLang::Pack(l) => l.primary(),
        _ => return None,
    })
}

/// The letter without its accent.
fn plain(c: char) -> char {
    match c {
        'à' | 'á' | 'â' | 'ä' => 'a',
        'è' | 'é' | 'ê' | 'ë' => 'e',
        'ì' | 'í' | 'î' | 'ï' => 'i',
        'ò' | 'ó' | 'ô' | 'ö' => 'o',
        'ù' | 'ú' | 'û' | 'ü' => 'u',
        c => c,
    }
}

/// Where `word` may be broken, as numbers of letters before the hyphen. `None`: WordCraft's own rules
/// know the language, or no rules do ([`super::justify::has_rules`]).
pub(super) fn points(word: &str, lang: ProofLang) -> Option<Vec<usize>> {
    let language = language(&lang)?;
    let letters: Vec<char> = word.chars().map(|c| if c == '\u{2019}' { '\'' } else { c.to_lowercase().next().unwrap_or(c) }).collect();
    let cyrillic = letters.iter().any(|c| ('\u{400}'..='\u{52f}').contains(c));
    let by_file = file(language, cyrillic).map(rules);
    let by_syllable = syllables(language);
    if by_file.is_none() && by_syllable.is_none() {
        return None;
    }
    let mut out = Vec::new();
    let mut start = 0;
    // An article or an ending set off by an apostrophe is a word of its own.
    for part in letters.split(|c| *c == '\'') {
        let (found, left, right) = match (&by_file, by_syllable) {
            (Some(r), _) => (r.points(part), r.left, r.right),
            (None, Some(s)) => (s.points(part), 2, 2),
            (None, None) => (Vec::new(), 2, 2),
        };
        if part.len() >= 5 {
            out.extend(found.into_iter().filter(|p| *p >= left && *p + right <= part.len()).map(|p| start + p));
        }
        start += part.len() + 1;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn broken(word: &str, tag: &str) -> String {
        let points = points(word, ProofLang::from_tag(Some(tag))).unwrap_or_else(|| panic!("no rules for {tag}"));
        word.chars().enumerate().flat_map(|(i, c)| points.contains(&i).then_some('-').into_iter().chain([c])).collect()
    }

    #[test]
    fn words_break_by_the_rules_of_their_own_language() {
        for (tag, word) in [
            ("fr-FR", "res-pon-sa-bi-li-té"),
            ("fr-CA", "l’ad-mi-nis-tra-tion"),
            ("es-ES", "res-pon-sa-bi-li-dad"),
            ("es-MX", "ca-rac-te-rís-ti-ca"),
            ("ca-ES", "res-pon-sa-bi-li-tat"),
            ("nl-NL", "ver-ant-woor-de-lijk-heid"),
            ("sv-SE", "an-svars-ta-gan-de"),
            ("fi-FI", "vas-tuul-li-suus"),
            ("hu-HU", "fe-le-lős-ség"),
            ("hr-HR", "od-go-vor-nost"),
            ("sr-Cyrl-RS", "од-го-вор-ност"),
            ("sr-Latn-RS", "od-go-vor-nost"),
            ("cs-CZ", "od-po-věd-nost"),
            ("cs-CZ", "čtvr-tek"),
            ("sk-SK", "zod-po-ved-nosť"),
            ("kk-KZ", "жа-уап-кер-ші-лік"),
            ("sq-AL", "për-gje-gjë-si"),
            ("ga-IE", "freag-racht"),
            ("ro-RO", "res-pon-sa-bi-li-ta-te"),
            ("id-ID", "ber-tang-gung"),
            ("lv-LV", "at-bil-dī-ba"),
            ("mk-MK", "од-го-вор-ност"),
            ("eo", "res-pon-d-eco"),
            ("fur-IT", "res-pon-sa-bi-li-tât"),
            ("grc", "ἄν-θρω-πος"),
        ] {
            assert_eq!(broken(&word.replace('-', ""), tag), word, "{tag}");
        }
        // the breaks of every other language with a file or syllables, looked at one by one
        for (tag, word) in [
            ("da-DK", "ansvarlighed"), ("nb-NO", "ansvarlighet"), ("nn-NO", "kjennskapen"), ("et-EE", "vastutustundlik"), ("lt-LT", "atsakomybė"),
            ("is-IS", "ábyrgðarfullur"), ("sl-SI", "odgovornost"), ("el-GR", "υπευθυνότητα"), ("uk-UA", "відповідальність"), ("be-BY", "адказнасць"),
            ("gl-ES", "responsabilidade"), ("eu-ES", "erantzukizuna"), ("la", "responsabilitas"), ("af-ZA", "verantwoordelikheid"), ("cy-GB", "cyfrifoldeb"),
            ("ka-GE", "პასუხისმგებლობა"), ("mn-MN", "хариуцлага"), ("oc-FR", "responsabilitat"), ("rm-CH", "responsabladad"),
            ("tk-TM", "jogapkärçilik"), ("ku-TR", "berpirsiyarî"), ("pms", "responsabilità"), ("hsb-DE", "zamołwitosć"), ("ia", "responsabilitate"),
            ("hy-AM", "պատասխանատվություն"), ("ga-IE", "freagracht"), ("sq-AL", "përgjegjësi"), ("bs-Latn-BA", "odgovornost"), ("ms-MY", "tanggungjawab"),
        ] {
            let shown = broken(word, tag);
            println!("{tag} {shown}");
            assert!(shown.contains('-'), "{tag} {word}");
        }
    }

    #[test]
    fn a_language_with_no_rules_and_one_wordcraft_knows_are_left_to_it() {
        for tag in ["ja-JP", "sw-KE", "de-DE", "en-GB", "x-none"] {
            assert_eq!(points("abcdefghij", ProofLang::from_tag(Some(tag))), None, "{tag}");
        }
        // a word with letters the rules don't know is not broken
        assert_eq!(points("Владимирович", ProofLang::Es), Some(Vec::new()));
    }
}
