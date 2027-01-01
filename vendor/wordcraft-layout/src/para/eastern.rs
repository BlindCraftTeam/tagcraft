//! TagCraft: the font Chinese, Japanese and Korean text is drawn in when its own is not on the
//! computer. One character is written a little differently in each of these languages, and most
//! fonts are made for one of them, so the stand-in is one made for the text's own language, with
//! strokes like the missing font's (Mincho, Song and Batang, or Gothic and Hei). (Upstream took the
//! first font that has the characters: Japanese came out in a Korean font.)

use wordcraft_fonts::{FaceRef, FontDb};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tongue {
    Japanese,
    Korean,
    Simplified,
    Traditional,
}

/// The fonts to look for, in order: those with thick and thin strokes, then the even ones.
fn fonts(tongue: Tongue) -> [&'static [&'static str]; 2] {
    match tongue {
        Tongue::Japanese => [
            &["MS Mincho", "Yu Mincho", "Hiragino Mincho ProN", "Noto Serif CJK JP", "Noto Serif JP", "Source Han Serif", "IPAexMincho", "IPAMincho", "TakaoMincho"],
            &["MS Gothic", "Yu Gothic", "Meiryo", "Hiragino Sans", "Hiragino Kaku Gothic ProN", "Noto Sans CJK JP", "Noto Sans JP", "Source Han Sans", "IPAexGothic", "IPAGothic", "TakaoGothic"],
        ],
        Tongue::Korean => [
            &["Batang", "AppleMyungjo", "Noto Serif CJK KR", "Noto Serif KR", "NanumMyeongjo", "UnBatang"],
            &["Malgun Gothic", "Gulim", "Dotum", "Apple SD Gothic Neo", "Noto Sans CJK KR", "Noto Sans KR", "NanumGothic", "UnDotum"],
        ],
        Tongue::Simplified => [
            &["SimSun", "Songti SC", "STSong", "Noto Serif CJK SC", "Noto Serif SC", "AR PL UMing CN"],
            &["Microsoft YaHei", "SimHei", "DengXian", "PingFang SC", "Heiti SC", "Noto Sans CJK SC", "Noto Sans SC", "WenQuanYi Micro Hei"],
        ],
        Tongue::Traditional => [
            &["MingLiU", "PMingLiU", "Songti TC", "LiSong Pro", "Noto Serif CJK TC", "Noto Serif TC", "AR PL UMing TW"],
            &["Microsoft JhengHei", "PingFang TC", "Heiti TC", "Noto Sans CJK TC", "Noto Sans TC", "WenQuanYi Micro Hei"],
        ],
    }
}

/// What a font's name says: the language it is made for, and whether its strokes are even.
fn named(font: &str) -> (Option<Tongue>, Option<bool>) {
    // "ＭＳ 明朝" in full-width letters is "MS 明朝".
    let name: String = font
        .chars()
        .map(|c| match c {
            '\u{FF01}'..='\u{FF5E}' => char::from_u32(u32::from(c) - 0xFEE0).unwrap_or(c),
            '\u{3000}' => ' ',
            c => c,
        })
        .flat_map(char::to_lowercase)
        .collect();
    let any = |words: &[&str]| words.iter().any(|w| name.contains(w));
    let tongue = if any(&["mincho", "明朝", "ゴシック", "ms gothic", "ms pgothic", "ms ui gothic", "meiryo", "メイリオ", "yu gothic", "游", "hiragino", "ヒラギノ", "ipa", "osaka"]) {
        Some(Tongue::Japanese)
    } else if any(&["batang", "gulim", "dotum", "gungsuh", "malgun", "nanum", "myungjo", "myeongjo"]) || name.chars().any(hangul) {
        Some(Tongue::Korean)
    } else if any(&["mingliu", "細明體", "標楷體", "明體", "dfkai", "jhenghei", "正黑體", "楷體", "宋體"]) {
        Some(Tongue::Traditional)
    } else if any(&["simsun", "simhei", "宋体", "黑体", "仿宋", "楷体", "fangsong", "kaiti", "yahei", "雅黑", "dengxian", "等线", "stsong", "stheiti", "stkaiti", "隶书", "幼圆"]) {
        Some(Tongue::Simplified)
    } else {
        None
    };
    let even = if any(&["gothic", "ゴシック", "hei", "黑", "gulim", "굴림", "dotum", "돋움", "고딕", "meiryo", "メイリオ", "dengxian", "等线", "osaka"]) {
        Some(true)
    } else {
        tongue.is_some().then_some(false)
    };
    (tongue, even)
}

fn hangul(c: char) -> bool {
    matches!(u32::from(c), 0x1100..=0x11FF | 0x3130..=0x318F | 0xAC00..=0xD7AF)
}

fn kana(c: char) -> bool {
    matches!(u32::from(c), 0x3041..=0x30FA | 0x30FD..=0x30FF | 0x31F0..=0x31FF | 0xFF66..=0xFF9D)
}

fn of_language(tag: &str) -> Option<Tongue> {
    let tag = tag.trim().to_ascii_lowercase().replace('_', "-");
    let mut parts = tag.split('-');
    match parts.next()? {
        "ja" => Some(Tongue::Japanese),
        "ko" => Some(Tongue::Korean),
        "zh" if parts.any(|p| matches!(p, "tw" | "hk" | "mo" | "hant")) => Some(Tongue::Traditional),
        "zh" => Some(Tongue::Simplified),
        _ => None,
    }
}

/// The face for `chars`, which the font `font` would draw if the computer had it: `None` when
/// nothing says their language, or no font for it has them all. `languages` are the text's own and
/// the document's.
pub(super) fn stand_in(db: &FontDb, font: &str, languages: [Option<&str>; 2], chars: &[char], bold: bool, italic: bool) -> Option<FaceRef> {
    let (tongue, even) = named(font);
    let letters = || {
        let has = |of: fn(char) -> bool| chars.iter().any(|c| of(*c));
        if has(hangul) { Some(Tongue::Korean) } else { has(kana).then_some(Tongue::Japanese) }
    };
    let [thick_and_thin, plain] = fonts(tongue.or_else(letters).or_else(|| languages.into_iter().flatten().find_map(of_language))?);
    let (first, then) = if even == Some(true) { (plain, thick_and_thin) } else { (thick_and_thin, plain) };
    let style = match (bold, italic) {
        (true, true) => "Bold Italic",
        (true, false) => "Bold",
        (false, true) => "Italic",
        _ => "Regular",
    };
    first.iter().chain(then).filter(|f| db.has_family(f)).map(|f| db.face(f, style)).find(|f| chars.iter().all(|c| f.covers(*c))).map(|f| FaceRef::of(&f))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fonts_name_says_its_language_and_its_strokes() {
        let of = |font: &str| {
            let (tongue, even) = named(font);
            (tongue.expect(font), even.expect(font))
        };
        for (font, said) in [
            ("ＭＳ Ｐ明朝", (Tongue::Japanese, false)),
            ("MS PGothic", (Tongue::Japanese, true)),
            ("游ゴシック", (Tongue::Japanese, true)),
            ("바탕", (Tongue::Korean, false)),
            ("맑은 고딕", (Tongue::Korean, true)),
            ("宋体", (Tongue::Simplified, false)),
            ("SimHei", (Tongue::Simplified, true)),
            ("新細明體", (Tongue::Traditional, false)),
            ("Microsoft JhengHei", (Tongue::Traditional, true)),
        ] {
            assert_eq!(of(font), said, "{font}");
        }
        assert_eq!((named("Old Garden Serif"), named("Century Gothic")), ((None, None), (None, Some(true))));
        assert_eq!((of_language("zh-TW"), of_language("zh-CN"), of_language("en-US")), (Some(Tongue::Traditional), Some(Tongue::Simplified), None));
    }
}
