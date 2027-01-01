//! Number formats the document model shows as plain digits: Hebrew, Hindi, Thai and Vietnamese ones and
//! amounts of baht. Their letters and first words are those of [MS-DOCX]'s numFmt table, where Word's
//! `hindiVowels` are the consonants and its `hindiConsonants` the vowels.

/// `n` in the format an `ST_NumberFormat` value names; `None` for one that isn't among these, or a number
/// it has no way to write.
pub fn write(format: &str, n: u32) -> Option<String> {
    if n == 0 {
        return None;
    }
    match format {
        "hebrew1" => hebrew(n),
        "hebrew2" => Some(hebrew_letter(n)),
        "hindiVowels" => repeated(('\u{0915}'..='\u{0939}').map(String::from).collect(), n),
        "hindiConsonants" => {
            let ends = ["\u{0905}\u{0902}", "\u{0905}\u{0903}"];
            repeated(('\u{0905}'..='\u{0914}').map(String::from).chain(ends.map(String::from)).collect(), n)
        }
        "hindiNumbers" => Some(n.to_string().chars().filter_map(|c| char::from_u32(0x0966 + c.to_digit(10)?)).collect()),
        "hindiCounting" => Some(hindi(n)),
        // Kho khuat and kho khon are no longer written, and ru and lu are vowels.
        "thaiLetters" => {
            let out = ['\u{0E03}', '\u{0E05}', '\u{0E06}', '\u{0E24}', '\u{0E26}'];
            repeated(('\u{0E01}'..='\u{0E2E}').filter(|c| !out.contains(c)).map(String::from).collect(), n)
        }
        "thaiCounting" => Some(thai(n)),
        "bahtText" => Some(format!("{}บาทถ้วน", thai(n))),
        "vietnameseCounting" => Some(vietnamese(n)),
        _ => None,
    }
}

/// Past the last letter the letters start again, doubled, then trebled, as a, b … z, aa, bb.
fn repeated(letters: Vec<String>, n: u32) -> Option<String> {
    let i = usize::try_from(n - 1).ok()?;
    let times = i / letters.len() + 1;
    (times <= 30).then(|| letters.get(i % letters.len()).map(|l| l.repeat(times)))?
}

const HEBREW: [char; 22] =
    ['א', 'ב', 'ג', 'ד', 'ה', 'ו', 'ז', 'ח', 'ט', 'י', 'כ', 'ל', 'מ', 'נ', 'ס', 'ע', 'פ', 'צ', 'ק', 'ר', 'ש', 'ת'];

/// Letters added up: 400 is the highest, and 15 and 16 are 9 with 6 and 7.
fn hebrew(n: u32) -> Option<String> {
    if n > 9999 {
        return None;
    }
    let letter = |i: u32| HEBREW.get(i as usize).copied();
    let mut out = "ת".repeat((n / 400) as usize);
    let mut left = n % 400;
    if left >= 100 {
        out.extend(letter(17 + left / 100));
        left %= 100;
    }
    if left == 15 || left == 16 {
        out.push('ט');
        left -= 9;
    }
    if left >= 10 {
        out.extend(letter(8 + left / 10));
        left %= 10;
    }
    if left > 0 {
        out.extend(letter(left - 1));
    }
    Some(out)
}

/// The alphabet; past its end, the last letter once for each time round, then the letter reached.
fn hebrew_letter(n: u32) -> String {
    let (rounds, i) = (((n - 1) / 22).min(30), ((n - 1) % 22) as usize);
    let mut out = "ת".repeat(rounds as usize);
    out.extend(HEBREW.get(i));
    out
}

const HINDI: &str = "शून्य एक दो तीन चार पाँच छह सात आठ नौ दस ग्यारह बारह तेरह चौदह पंद्रह सोलह सत्रह अठारह उन्नीस बीस इक्कीस बाईस तेईस चौबीस पच्चीस छब्बीस सत्ताईस अट्ठाईस उनतीस तीस इकतीस बत्तीस तैंतीस चौंतीस पैंतीस छत्तीस सैंतीस अड़तीस उनतालीस चालीस इकतालीस बयालीस तैंतालीस चौवालीस पैंतालीस छियालीस सैंतालीस अड़तालीस उनचास पचास इक्यावन बावन तिरपन चौवन पचपन छप्पन सत्तावन अट्ठावन उनसठ साठ इकसठ बासठ तिरसठ चौंसठ पैंसठ छियासठ सड़सठ अड़सठ उनहत्तर सत्तर इकहत्तर बहत्तर तिहत्तर चौहत्तर पचहत्तर छिहत्तर सतहत्तर अठहत्तर उन्यासी अस्सी इक्यासी बयासी तिरासी चौरासी पचासी छियासी सत्तासी अट्ठासी नवासी नब्बे इक्यानवे बानवे तिरानवे चौरानवे पचानवे छियानवे सत्तानवे अट्ठानवे निन्यानवे";

fn hindi(n: u32) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut left = n;
    for (size, name) in [(10_000_000, "करोड़"), (100_000, "लाख"), (1000, "हज़ार"), (100, "सौ")] {
        if left >= size {
            out.push(format!("{} {name}", hindi(left / size)));
            left %= size;
        }
    }
    if left > 0 {
        out.extend(HINDI.split(' ').nth(left as usize).map(String::from));
    }
    out.join(" ")
}

fn thai(n: u32) -> String {
    const ONES: [&str; 10] = ["", "หนึ่ง", "สอง", "สาม", "สี่", "ห้า", "หก", "เจ็ด", "แปด", "เก้า"];
    const PLACES: [(u32, &str); 5] = [(100_000, "แสน"), (10_000, "หมื่น"), (1000, "พัน"), (100, "ร้อย"), (10, "สิบ")];
    let mut out = String::new();
    if n >= 1_000_000 {
        out = format!("{}ล้าน", thai(n / 1_000_000));
    }
    let mut left = n % 1_000_000;
    for (size, name) in PLACES {
        let d = left / size;
        left %= size;
        if d == 0 {
            continue;
        }
        out.push_str(match (size, d) {
            (10, 1) => "",
            (10, 2) => "ยี่",
            _ => ONES.get(d as usize).copied().unwrap_or(""),
        });
        out.push_str(name);
    }
    out.push_str(if left == 1 && n > 1 { "เอ็ด" } else { ONES.get(left as usize).copied().unwrap_or("") });
    out
}

fn vietnamese(n: u32) -> String {
    const ONES: [&str; 10] = ["không", "một", "hai", "ba", "bốn", "năm", "sáu", "bảy", "tám", "chín"];
    let one = |d: u32| ONES.get(d as usize).copied().unwrap_or("");
    let mut out: Vec<String> = Vec::new();
    let mut left = n;
    let mut began = false;
    for (size, name) in [(1_000_000_000, "tỷ"), (1_000_000, "triệu"), (1000, "nghìn")] {
        if left >= size {
            out.push(format!("{} {name}", vietnamese(left / size)));
            left %= size;
            began = true;
        }
    }
    if left >= 100 || (began && left > 0) {
        out.push(format!("{} trăm", one(left / 100)));
        left %= 100;
        began = true;
    }
    let (tens, ones) = (left / 10, left % 10);
    match tens {
        0 if ones == 0 => {}
        0 if began => out.push(format!("linh {}", one(ones))),
        0 => out.push(one(ones).into()),
        _ => {
            out.push(if tens == 1 { "mười".into() } else { format!("{} mươi", one(tens)) });
            match ones {
                0 => {}
                1 if tens > 1 => out.push("mốt".into()),
                5 => out.push("lăm".into()),
                d => out.push(one(d).into()),
            }
        }
    }
    out.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_written_as_word_names_them() {
        let all = |format, ns: &[u32]| ns.iter().filter_map(|n| write(format, *n)).collect::<Vec<_>>().join(",");
        assert_eq!(all("hebrew1", &[1, 10, 11, 15, 16, 22, 100, 415, 999]), "א,י,יא,טו,טז,כב,ק,תטו,תתקצט");
        assert_eq!(all("hebrew2", &[1, 2, 3, 22, 23]), "א,ב,ג,ת,תא");
        assert_eq!(all("hindiVowels", &[1, 2, 3, 37, 38]), "क,ख,ग,ह,कक");
        assert_eq!(all("hindiConsonants", &[1, 2, 3, 17]), "अ,आ,इ,अं");
        assert_eq!(all("hindiNumbers", &[1, 23]), "१,२३");
        assert_eq!(all("hindiCounting", &[1, 2, 3, 50, 99, 105]), "एक,दो,तीन,पचास,निन्यानवे,एक सौ पाँच");
        assert_eq!(all("thaiLetters", &[1, 2, 3, 4, 41, 42]), "ก,ข,ค,ง,ฮ,กก");
        assert_eq!(all("thaiCounting", &[1, 2, 3, 11, 21, 101]), "หนึ่ง,สอง,สาม,สิบเอ็ด,ยี่สิบเอ็ด,หนึ่งร้อยเอ็ด");
        assert_eq!(all("bahtText", &[5]), "ห้าบาทถ้วน");
        assert_eq!(all("vietnameseCounting", &[1, 2, 3, 11, 15, 21, 105]), "một,hai,ba,mười một,mười lăm,hai mươi mốt,một trăm linh năm");
        assert_eq!(write("decimal", 3), None);
    }
}
