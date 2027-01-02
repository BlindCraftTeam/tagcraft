//! What a DATE or TIME field shows: Word writes the day and time it opens or prints the file there, not
//! those saved in it.

use chrono::{Datelike, NaiveDateTime, Timelike};

/// What the field `code` shows now, in the language `lang` of its text; `shown` is what the file saved.
/// `None` for any other field, for one in another calendar, and for a language whose names of months or
/// days are not known here: those keep what was saved.
pub fn now(code: &str, shown: &str, lang: Option<&str>) -> Option<String> {
    let name = code.split_whitespace().next()?;
    if !name.eq_ignore_ascii_case("DATE") && !name.eq_ignore_ascii_case("TIME") {
        return None;
    }
    at(chrono::Local::now().naive_local(), code, shown, right_to_left(shown).or(lang).unwrap_or("en-US"))
}

/// The language of a saved date in Arabic or Hebrew letters, which the field's text names apart from its
/// other one. The Arabic months are those the saved date uses: the eastern countries have names of their own.
fn right_to_left(shown: &str) -> Option<&'static str> {
    let has = |from: char, to: char| shown.chars().any(|c| (from..=to).contains(&c));
    // Persian and Urdu write with these letters too, and have months of their own.
    if has('\u{5D0}', '\u{5EA}') {
        Some("he")
    } else if has('\u{620}', '\u{64A}') && !shown.contains(['\u{67E}', '\u{686}', '\u{698}', '\u{6A9}', '\u{6AF}', '\u{6CC}', '\u{6D2}']) {
        let eastern = ["كانون", "شباط", "آذار", "نيسان", "أيار", "حزيران", "تموز", "آب", "أيلول", "تشرين"];
        Some(if eastern.iter().any(|m| shown.contains(m)) { "ar-eastern" } else { "ar" })
    } else {
        None
    }
}

fn at(now: NaiveDateTime, code: &str, shown: &str, lang: &str) -> Option<String> {
    let lower = code.to_ascii_lowercase();
    if [r"\h", r"\s", r"\u"].iter().any(|s| lower.split_whitespace().any(|w| w == *s)) {
        return None;
    }
    let picture = match picture(code) {
        Some(p) => p,
        None => plain(shown, lang)?,
    };
    let text = write(now, &picture, names(lang))?;
    let text = if lang.starts_with("ar") { text.replace(',', "،") } else { text };
    Some(match lower.split(r"\*").skip(1).filter_map(|s| s.split_whitespace().next()).find(|s| *s != "mergeformat" && *s != "charformat") {
        Some("upper") => text.to_uppercase(),
        Some("lower") => text.to_lowercase(),
        Some("firstcap" | "caps") => {
            let mut letters = text.chars();
            letters.next().map_or(String::new(), |c| c.to_uppercase().chain(letters).collect())
        }
        _ => text,
    })
}

/// The picture after `\@`: in quotes, or up to the next space.
fn picture(code: &str) -> Option<String> {
    let rest = code.split_once(r"\@")?.1.trim_start();
    let quote = |c: char| matches!(c, '"' | '\u{201C}' | '\u{201D}' | '\u{201E}');
    let quoted = rest.starts_with(quote);
    let mut out = String::new();
    let mut letters = rest.chars().skip(usize::from(quoted)).peekable();
    while let Some(c) = letters.next() {
        if c == '\\' {
            // An escaped sign stands for itself.
            if let Some(next) = letters.next() {
                out.extend(['\'', next, '\'']);
            }
        } else if (quoted && quote(c)) || (!quoted && c.is_whitespace()) {
            break;
        } else {
            out.push(c);
        }
    }
    (!out.trim().is_empty()).then_some(out)
}

/// The picture of a field that has none: the one its saved text was written by.
fn plain(shown: &str, lang: &str) -> Option<String> {
    let shown = shown.trim();
    let numbers: Vec<&str> = shown.split(|c: char| !c.is_ascii_digit()).filter(|n| !n.is_empty()).collect();
    let signs: Vec<&str> = shown.split(|c: char| c.is_ascii_digit()).filter(|s| !s.is_empty()).collect();
    let american = lang.eq_ignore_ascii_case("en-US");
    let two = |n: &str, one: &str| if n.len() == 2 && (n.starts_with('0') || !american) { one.repeat(2) } else { one.to_string() };
    let year = |n: &str| "y".repeat(n.len());
    if shown.contains(':') {
        let half = signs.iter().any(|s| s.trim().to_ascii_lowercase().replace('.', "").starts_with(['a', 'p']) && s.trim().len() >= 2);
        let seconds = if numbers.len() >= 3 { ":ss" } else { "" };
        return Some(if half { format!("h:mm{seconds} AM/PM") } else { format!("{}:mm{seconds}", if numbers.first()?.starts_with('0') { "HH" } else { "H" }) });
    }
    let [a, b, c] = numbers.as_slice() else { return None };
    let between = |k: usize| signs.get(k).filter(|s| s.chars().all(|c| !c.is_alphabetic())).map(|s| s.to_string());
    let (first, second) = (between(0)?, between(1)?);
    let end = signs.get(2).copied().unwrap_or("");
    if a.len() == 4 {
        return Some(format!("{}{first}{}{second}{}'{end}'", year(a), two(b, "M"), two(c, "d")));
    }
    if american {
        return Some(format!("{}{first}{}{second}{}'{end}'", two(a, "M"), two(b, "d"), year(c)));
    }
    Some(format!("{}{first}{}{second}{}'{end}'", two(a, "d"), two(b, "M"), year(c)))
}

fn write(now: NaiveDateTime, picture: &str, names: Option<&Names>) -> Option<String> {
    let letters: Vec<char> = picture.chars().collect();
    let mut out = String::new();
    let day_shown = {
        let mut quoted = false;
        let mut run = 0;
        let mut found = false;
        for c in letters.iter().chain(&[' ']) {
            quoted ^= *c == '\'';
            if !quoted && matches!(c, 'd' | 'D') {
                run += 1;
            } else {
                found |= run == 1 || run == 2;
                run = 0;
            }
        }
        found
    };
    let mut i = 0;
    while let Some(&c) = letters.get(i) {
        if c == '\'' {
            let end = letters.iter().skip(i + 1).position(|c| *c == '\'').map_or(letters.len(), |n| i + 1 + n);
            out.extend(letters.get(i + 1..end)?);
            i = end + 1;
            continue;
        }
        let half: String = letters.iter().skip(i).take(5).collect();
        if half.eq_ignore_ascii_case("am/pm") {
            let text = if now.hour() < 12 { "AM" } else { "PM" };
            // Word writes the letters small where the picture does.
            out.push_str(&if half.starts_with('a') { text.to_lowercase() } else { text.to_string() });
            i += 5;
            continue;
        }
        let n = letters.iter().skip(i).take_while(|l| **l == c).count();
        let number = |v: u32| if n >= 2 { format!("{v:02}") } else { v.to_string() };
        let month = now.month0() as usize;
        let weekday = now.weekday().num_days_from_sunday() as usize;
        let nth = |list: &'static str, k: usize| list.split(' ').nth(k).map(|w| w.replace('_', " "));
        match c {
            'M' if n >= 4 => out.push_str(&nth(names.map(|l| if day_shown { l.of_months } else { l.months })?, month)?),
            'M' if n == 3 => out.push_str(&nth(names?.short_months, month)?),
            'M' => out.push_str(&number(now.month())),
            'd' | 'D' if n >= 4 => out.push_str(&nth(names?.days, weekday)?),
            'd' | 'D' if n == 3 => out.push_str(&nth(names?.short_days, weekday)?),
            'd' | 'D' => out.push_str(&number(now.day())),
            'y' | 'Y' if n >= 3 => out.push_str(&format!("{:04}", now.year())),
            'y' | 'Y' => out.push_str(&format!("{:02}", now.year().rem_euclid(100))),
            'H' => out.push_str(&number(now.hour())),
            'h' => out.push_str(&number((now.hour() + 11) % 12 + 1)),
            'm' => out.push_str(&number(now.minute())),
            's' | 'S' => out.push_str(&number(now.second())),
            _ => out.extend(std::iter::repeat_n(c, n)),
        }
        i += n;
    }
    Some(out)
}

/// The names of a language: its months, those as they stand after a day, the short ones, and the days from
/// Sunday. A `_` is a space within a name.
struct Names {
    lang: &'static str,
    months: &'static str,
    of_months: &'static str,
    short_months: &'static str,
    days: &'static str,
    short_days: &'static str,
}

fn names(lang: &str) -> Option<&'static Names> {
    let main = lang.split(['-', '_']).next()?.to_ascii_lowercase();
    let main = match main.as_str() {
        "no" => "nb",
        "ar" if lang == "ar-eastern" => lang,
        main => main,
    };
    NAMES.iter().find(|n| n.lang == main)
}

/// The name of month `m` (1 to 12) or, with `days`, of day of the week `m` (0 is Sunday) in the language
/// with Windows' number `lcid`, as a chart's number format gives it (`[$-40E]mmmm`). `after_day`: as it
/// reads after the day's number. `None` for a language whose names are not known here.
pub fn name_in(lcid: u32, m: u32, days: bool, short: bool, after_day: bool) -> Option<&'static str> {
    const LANGUAGES: [(u32, &str); 29] = [(0x01, "ar"), (0x02, "bg"), (0x04, "zh"), (0x05, "cs"), (0x06, "da"), (0x07, "de"), (0x08, "el"), (0x09, "en"), (0x0A, "es"), (0x0B, "fi"), (0x0C, "fr"), (0x0D, "he"), (0x0E, "hu"), (0x10, "it"), (0x11, "ja"), (0x12, "ko"), (0x13, "nl"), (0x14, "nb"), (0x15, "pl"), (0x16, "pt"), (0x18, "ro"), (0x19, "ru"), (0x1A, "hr"), (0x1B, "sk"), (0x1D, "sv"), (0x1F, "tr"), (0x21, "id"), (0x22, "uk"), (0x24, "sl")];
    let lang = if lcid & 0xFFFF == 0x0814 { "nn" } else { LANGUAGES.iter().find(|l| l.0 == lcid & 0x3FF)?.1 };
    let n = names(lang)?;
    let (list, k) = match (days, short) {
        (true, true) => (n.short_days, m),
        (true, false) => (n.days, m),
        (false, true) => (n.short_months, m.checked_sub(1)?),
        (false, false) => (if after_day { n.of_months } else { n.months }, m.checked_sub(1)?),
    };
    list.split(' ').nth(k as usize)
}

/// A language whose months read the same after a day.
const fn same(lang: &'static str, months: &'static str, short_months: &'static str, days: &'static str, short_days: &'static str) -> Names {
    Names { lang, months, of_months: months, short_months, days, short_days }
}

const EAST: &str = "1月 2月 3月 4月 5月 6月 7月 8月 9月 10月 11月 12月";

static NAMES: [Names; 31] = [
    same("en", "January February March April May June July August September October November December", "Jan Feb Mar Apr May Jun Jul Aug Sep Oct Nov Dec", "Sunday Monday Tuesday Wednesday Thursday Friday Saturday", "Sun Mon Tue Wed Thu Fri Sat"),
    same("es", "enero febrero marzo abril mayo junio julio agosto septiembre octubre noviembre diciembre", "ene. feb. mar. abr. may. jun. jul. ago. sep. oct. nov. dic.", "domingo lunes martes miércoles jueves viernes sábado", "do. lu. ma. mi. ju. vi. sá."),
    same("fr", "janvier février mars avril mai juin juillet août septembre octobre novembre décembre", "janv. févr. mars avr. mai juin juil. août sept. oct. nov. déc.", "dimanche lundi mardi mercredi jeudi vendredi samedi", "dim. lun. mar. mer. jeu. ven. sam."),
    same("de", "Januar Februar März April Mai Juni Juli August September Oktober November Dezember", "Jan Feb Mrz Apr Mai Jun Jul Aug Sep Okt Nov Dez", "Sonntag Montag Dienstag Mittwoch Donnerstag Freitag Samstag", "So Mo Di Mi Do Fr Sa"),
    same("it", "gennaio febbraio marzo aprile maggio giugno luglio agosto settembre ottobre novembre dicembre", "gen feb mar apr mag giu lug ago set ott nov dic", "domenica lunedì martedì mercoledì giovedì venerdì sabato", "dom lun mar mer gio ven sab"),
    same("pt", "janeiro fevereiro março abril maio junho julho agosto setembro outubro novembro dezembro", "jan fev mar abr mai jun jul ago set out nov dez", "domingo segunda-feira terça-feira quarta-feira quinta-feira sexta-feira sábado", "dom seg ter qua qui sex sáb"),
    same("nl", "januari februari maart april mei juni juli augustus september oktober november december", "jan feb mrt apr mei jun jul aug sep okt nov dec", "zondag maandag dinsdag woensdag donderdag vrijdag zaterdag", "zo ma di wo do vr za"),
    same("sv", "januari februari mars april maj juni juli augusti september oktober november december", "jan feb mar apr maj jun jul aug sep okt nov dec", "söndag måndag tisdag onsdag torsdag fredag lördag", "sö må ti on to fr lö"),
    same("da", "januar februar marts april maj juni juli august september oktober november december", "jan feb mar apr maj jun jul aug sep okt nov dec", "søndag mandag tirsdag onsdag torsdag fredag lørdag", "sø ma ti on to fr lø"),
    same("nb", "januar februar mars april mai juni juli august september oktober november desember", "jan. feb. mars apr. mai juni juli aug. sep. okt. nov. des.", "søndag mandag tirsdag onsdag torsdag fredag lørdag", "sø. ma. ti. on. to. fr. lø."),
    same("nn", "januar februar mars april mai juni juli august september oktober november desember", "jan feb mar apr mai jun jul aug sep okt nov des", "søndag måndag tysdag onsdag torsdag fredag laurdag", "sø må ty on to fr la"),
    Names { lang: "fi", months: "tammikuu helmikuu maaliskuu huhtikuu toukokuu kesäkuu heinäkuu elokuu syyskuu lokakuu marraskuu joulukuu", of_months: "tammikuuta helmikuuta maaliskuuta huhtikuuta toukokuuta kesäkuuta heinäkuuta elokuuta syyskuuta lokakuuta marraskuuta joulukuuta", short_months: "tammi helmi maalis huhti touko kesä heinä elo syys loka marras joulu", days: "sunnuntai maanantai tiistai keskiviikko torstai perjantai lauantai", short_days: "su ma ti ke to pe la" },
    Names { lang: "pl", months: "styczeń luty marzec kwiecień maj czerwiec lipiec sierpień wrzesień październik listopad grudzień", of_months: "stycznia lutego marca kwietnia maja czerwca lipca sierpnia września października listopada grudnia", short_months: "sty lut mar kwi maj cze lip sie wrz paź lis gru", days: "niedziela poniedziałek wtorek środa czwartek piątek sobota", short_days: "niedz. pon. wt. śr. czw. pt. sob." },
    Names { lang: "cs", months: "leden únor březen duben květen červen červenec srpen září říjen listopad prosinec", of_months: "ledna února března dubna května června července srpna září října listopadu prosince", short_months: "led úno bře dub kvě čvn čvc srp zář říj lis pro", days: "neděle pondělí úterý středa čtvrtek pátek sobota", short_days: "ne po út st čt pá so" },
    Names { lang: "sk", months: "január február marec apríl máj jún júl august september október november december", of_months: "januára februára marca apríla mája júna júla augusta septembra októbra novembra decembra", short_months: "jan feb mar apr máj jún júl aug sep okt nov dec", days: "nedeľa pondelok utorok streda štvrtok piatok sobota", short_days: "ne po ut st št pi so" },
    same("hu", "január február március április május június július augusztus szeptember október november december", "jan. febr. márc. ápr. máj. jún. júl. aug. szept. okt. nov. dec.", "vasárnap hétfő kedd szerda csütörtök péntek szombat", "V H K Sze Cs P Szo"),
    same("ro", "ianuarie februarie martie aprilie mai iunie iulie august septembrie octombrie noiembrie decembrie", "ian. feb. mar. apr. mai iun. iul. aug. sept. oct. nov. dec.", "duminică luni marți miercuri joi vineri sâmbătă", "D L Ma Mi J V S"),
    Names { lang: "ru", months: "январь февраль март апрель май июнь июль август сентябрь октябрь ноябрь декабрь", of_months: "января февраля марта апреля мая июня июля августа сентября октября ноября декабря", short_months: "янв фев мар апр май июн июл авг сен окт ноя дек", days: "воскресенье понедельник вторник среда четверг пятница суббота", short_days: "Вс Пн Вт Ср Чт Пт Сб" },
    Names { lang: "uk", months: "січень лютий березень квітень травень червень липень серпень вересень жовтень листопад грудень", of_months: "січня лютого березня квітня травня червня липня серпня вересня жовтня листопада грудня", short_months: "січ лют бер кві тра чер лип сер вер жов лис гру", days: "неділя понеділок вівторок середа четвер п'ятниця субота", short_days: "Нд Пн Вт Ср Чт Пт Сб" },
    same("bg", "януари февруари март април май юни юли август септември октомври ноември декември", "яну фев мар апр май юни юли авг сеп окт ное дек", "неделя понеделник вторник сряда четвъртък петък събота", "нед пон вт ср четв пет съб"),
    Names { lang: "hr", months: "siječanj veljača ožujak travanj svibanj lipanj srpanj kolovoz rujan listopad studeni prosinac", of_months: "siječnja veljače ožujka travnja svibnja lipnja srpnja kolovoza rujna listopada studenoga prosinca", short_months: "sij vlj ožu tra svi lip srp kol ruj lis stu pro", days: "nedjelja ponedjeljak utorak srijeda četvrtak petak subota", short_days: "ned pon uto sri čet pet sub" },
    same("sl", "januar februar marec april maj junij julij avgust september oktober november december", "jan. feb. mar. apr. maj jun. jul. avg. sep. okt. nov. dec.", "nedelja ponedeljek torek sreda četrtek petek sobota", "ned. pon. tor. sre. čet. pet. sob."),
    Names { lang: "el", months: "Ιανουάριος Φεβρουάριος Μάρτιος Απρίλιος Μάιος Ιούνιος Ιούλιος Αύγουστος Σεπτέμβριος Οκτώβριος Νοέμβριος Δεκέμβριος", of_months: "Ιανουαρίου Φεβρουαρίου Μαρτίου Απριλίου Μαΐου Ιουνίου Ιουλίου Αυγούστου Σεπτεμβρίου Οκτωβρίου Νοεμβρίου Δεκεμβρίου", short_months: "Ιαν Φεβ Μαρ Απρ Μαϊ Ιουν Ιουλ Αυγ Σεπ Οκτ Νοε Δεκ", days: "Κυριακή Δευτέρα Τρίτη Τετάρτη Πέμπτη Παρασκευή Σάββατο", short_days: "Κυρ Δευ Τρι Τετ Πεμ Παρ Σαβ" },
    same("tr", "Ocak Şubat Mart Nisan Mayıs Haziran Temmuz Ağustos Eylül Ekim Kasım Aralık", "Oca Şub Mar Nis May Haz Tem Ağu Eyl Eki Kas Ara", "Pazar Pazartesi Salı Çarşamba Perşembe Cuma Cumartesi", "Paz Pzt Sal Çar Per Cum Cmt"),
    same("id", "Januari Februari Maret April Mei Juni Juli Agustus September Oktober November Desember", "Jan Feb Mar Apr Mei Jun Jul Agt Sep Okt Nov Des", "Minggu Senin Selasa Rabu Kamis Jumat Sabtu", "Min Sen Sel Rab Kam Jum Sab"),
    same("ja", EAST, "1 2 3 4 5 6 7 8 9 10 11 12", "日曜日 月曜日 火曜日 水曜日 木曜日 金曜日 土曜日", "日 月 火 水 木 金 土"),
    same("zh", "一月 二月 三月 四月 五月 六月 七月 八月 九月 十月 十一月 十二月", EAST, "星期日 星期一 星期二 星期三 星期四 星期五 星期六", "周日 周一 周二 周三 周四 周五 周六"),
    same("ko", "1월 2월 3월 4월 5월 6월 7월 8월 9월 10월 11월 12월", "1 2 3 4 5 6 7 8 9 10 11 12", "일요일 월요일 화요일 수요일 목요일 금요일 토요일", "일 월 화 수 목 금 토"),
    same("ar", "يناير فبراير مارس أبريل مايو يونيو يوليو أغسطس سبتمبر أكتوبر نوفمبر ديسمبر", "يناير فبراير مارس أبريل مايو يونيو يوليو أغسطس سبتمبر أكتوبر نوفمبر ديسمبر", "الأحد الاثنين الثلاثاء الأربعاء الخميس الجمعة السبت", "الأحد الاثنين الثلاثاء الأربعاء الخميس الجمعة السبت"),
    same("ar-eastern", "كانون_الثاني شباط آذار نيسان أيار حزيران تموز آب أيلول تشرين_الأول تشرين_الثاني كانون_الأول", "كانون_الثاني شباط آذار نيسان أيار حزيران تموز آب أيلول تشرين_الأول تشرين_الثاني كانون_الأول", "الأحد الاثنين الثلاثاء الأربعاء الخميس الجمعة السبت", "الأحد الاثنين الثلاثاء الأربعاء الخميس الجمعة السبت"),
    same("he", "ינואר פברואר מרץ אפריל מאי יוני יולי אוגוסט ספטמבר אוקטובר נובמבר דצמבר", "ינו פבר מרץ אפר מאי יונ יול אוג ספט אוק נוב דצמ", "יום_ראשון יום_שני יום_שלישי יום_רביעי יום_חמישי יום_שישי שבת", "א ב ג ד ה ו ש"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_date_field_shows_the_day_it_is_printed() {
        let day = chrono::NaiveDate::from_ymd_opt(2026, 12, 3).unwrap().and_hms_opt(17, 5, 9).unwrap();
        let shows = |code: &str, shown: &str, lang: &str| at(day, code, shown, lang).unwrap_or_default();
        assert_eq!(shows(r#"DATE \@ "MMMM d, yyyy""#, "", "en-US"), "December 3, 2026");
        assert_eq!(shows(r#"TIME  \@ "dd MMMM yyyy' р.'" "#, "", "uk-UA"), "03 грудня 2026 р.");
        assert_eq!(shows(r#"DATE \@"d'. 'MMM\ yy""#, "", "de-DE"), "3. Dez 26");
        assert_eq!(shows(r#"TIME \@"dd\/MM\/yyyy\ H:mm:ss\ AM/PM""#, "", "en-GB"), "03/12/2026 17:05:09 PM");
        assert_eq!(shows(r#"DATE \@ "h:mm am/pm" "#, "", "en-US"), "5:05 pm");
        assert_eq!(shows(r#"DATE \@ "dddd, d. MMMM" \* Upper"#, "", "de-DE"), "DONNERSTAG, 3. DEZEMBER");
        assert_eq!(shows(r"DATE  \* MERGEFORMAT ", "27.02.2024", "ru-RU"), "03.12.2026");
        assert_eq!(shows(r"DATE", "2/7/2024", "en-US"), "12/3/2026");
        assert_eq!(shows(r"TIME  \* MERGEFORMAT ", "11:07", "ru-RU"), "17:05");
        assert_eq!(shows(r#"DATE \@ "MMMM""#, "", "pl-PL"), "grudzień");
        assert_eq!(shows(r#"DATE \@ "MMMM""#, "", "xx"), "");
        assert_eq!(now("SAVEDATE", "recently", None), None);
        assert_eq!([right_to_left("الأربعاء، 24 أيلول، 2025"), right_to_left("24 سبتمبر 2025"), right_to_left("May 2")], [Some("ar-eastern"), Some("ar"), None]);
        assert_eq!(shows(r#"DATE \@ "dddd, dd MMMM, yyyy""#, "", "ar-eastern"), "الخميس، 03 كانون الأول، 2026");
        assert_eq!(shows(r#"DATE \@ "dd MMMM yyyy""#, "", "ar-SA"), "03 ديسمبر 2026");
        for n in &NAMES {
            for (list, count) in [(n.months, 12), (n.of_months, 12), (n.short_months, 12), (n.days, 7), (n.short_days, 7)] {
                assert_eq!(list.split(' ').count(), count, "{} {list}", n.lang);
            }
        }
    }
}
