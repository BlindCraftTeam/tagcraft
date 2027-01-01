//! TagCraft: the language of text. A .doc file names a language by its Windows language id
//! (LCID, [MS-LCID]); the model names it as a .docx file does (`en-US`).

/// Windows language ids and the languages they name.
const NAMES: &[(u16, &str)] = &[
    (0x0401, "ar-SA"),
    (0x0801, "ar-IQ"),
    (0x0C01, "ar-EG"),
    (0x1001, "ar-LY"),
    (0x1401, "ar-DZ"),
    (0x1801, "ar-MA"),
    (0x1C01, "ar-TN"),
    (0x2001, "ar-OM"),
    (0x2401, "ar-YE"),
    (0x2801, "ar-SY"),
    (0x2C01, "ar-JO"),
    (0x3001, "ar-LB"),
    (0x3401, "ar-KW"),
    (0x3801, "ar-AE"),
    (0x3C01, "ar-BH"),
    (0x4001, "ar-QA"),
    (0x0402, "bg-BG"),
    (0x0403, "ca-ES"),
    (0x0404, "zh-TW"),
    (0x0804, "zh-CN"),
    (0x0C04, "zh-HK"),
    (0x1004, "zh-SG"),
    (0x1404, "zh-MO"),
    (0x0405, "cs-CZ"),
    (0x0406, "da-DK"),
    (0x0407, "de-DE"),
    (0x0807, "de-CH"),
    (0x0C07, "de-AT"),
    (0x1007, "de-LU"),
    (0x1407, "de-LI"),
    (0x0408, "el-GR"),
    (0x0409, "en-US"),
    (0x0809, "en-GB"),
    (0x0C09, "en-AU"),
    (0x1009, "en-CA"),
    (0x1409, "en-NZ"),
    (0x1809, "en-IE"),
    (0x1C09, "en-ZA"),
    (0x2009, "en-JM"),
    (0x2809, "en-BZ"),
    (0x2C09, "en-TT"),
    (0x3009, "en-ZW"),
    (0x3409, "en-PH"),
    (0x4009, "en-IN"),
    (0x4409, "en-MY"),
    (0x4809, "en-SG"),
    (0x040A, "es-ES"),
    (0x080A, "es-MX"),
    (0x0C0A, "es-ES"),
    (0x100A, "es-GT"),
    (0x140A, "es-CR"),
    (0x180A, "es-PA"),
    (0x1C0A, "es-DO"),
    (0x200A, "es-VE"),
    (0x240A, "es-CO"),
    (0x280A, "es-PE"),
    (0x2C0A, "es-AR"),
    (0x300A, "es-EC"),
    (0x340A, "es-CL"),
    (0x380A, "es-UY"),
    (0x3C0A, "es-PY"),
    (0x400A, "es-BO"),
    (0x440A, "es-SV"),
    (0x480A, "es-HN"),
    (0x4C0A, "es-NI"),
    (0x500A, "es-PR"),
    (0x540A, "es-US"),
    (0x040B, "fi-FI"),
    (0x040C, "fr-FR"),
    (0x080C, "fr-BE"),
    (0x0C0C, "fr-CA"),
    (0x100C, "fr-CH"),
    (0x140C, "fr-LU"),
    (0x180C, "fr-MC"),
    (0x040D, "he-IL"),
    (0x040E, "hu-HU"),
    (0x040F, "is-IS"),
    (0x0410, "it-IT"),
    (0x0810, "it-CH"),
    (0x0411, "ja-JP"),
    (0x0412, "ko-KR"),
    (0x0413, "nl-NL"),
    (0x0813, "nl-BE"),
    (0x0414, "nb-NO"),
    (0x0814, "nn-NO"),
    (0x0415, "pl-PL"),
    (0x0416, "pt-BR"),
    (0x0816, "pt-PT"),
    (0x0417, "rm-CH"),
    (0x0418, "ro-RO"),
    (0x0818, "ro-MD"),
    (0x0419, "ru-RU"),
    (0x0819, "ru-MD"),
    (0x041A, "hr-HR"),
    (0x101A, "hr-BA"),
    (0x141A, "bs-Latn-BA"),
    (0x201A, "bs-Cyrl-BA"),
    (0x081A, "sr-Latn-CS"),
    (0x0C1A, "sr-Cyrl-CS"),
    (0x181A, "sr-Latn-BA"),
    (0x1C1A, "sr-Cyrl-BA"),
    (0x241A, "sr-Latn-RS"),
    (0x281A, "sr-Cyrl-RS"),
    (0x2C1A, "sr-Latn-ME"),
    (0x301A, "sr-Cyrl-ME"),
    (0x041B, "sk-SK"),
    (0x041C, "sq-AL"),
    (0x041D, "sv-SE"),
    (0x081D, "sv-FI"),
    (0x041E, "th-TH"),
    (0x041F, "tr-TR"),
    (0x0420, "ur-PK"),
    (0x0820, "ur-IN"),
    (0x0421, "id-ID"),
    (0x0422, "uk-UA"),
    (0x0423, "be-BY"),
    (0x0424, "sl-SI"),
    (0x0425, "et-EE"),
    (0x0426, "lv-LV"),
    (0x0427, "lt-LT"),
    (0x0428, "tg-Cyrl-TJ"),
    (0x0429, "fa-IR"),
    (0x042A, "vi-VN"),
    (0x042B, "hy-AM"),
    (0x042C, "az-Latn-AZ"),
    (0x082C, "az-Cyrl-AZ"),
    (0x042D, "eu-ES"),
    (0x042E, "hsb-DE"),
    (0x082E, "dsb-DE"),
    (0x042F, "mk-MK"),
    (0x0432, "tn-ZA"),
    (0x0434, "xh-ZA"),
    (0x0435, "zu-ZA"),
    (0x0436, "af-ZA"),
    (0x0437, "ka-GE"),
    (0x0438, "fo-FO"),
    (0x0439, "hi-IN"),
    (0x043A, "mt-MT"),
    (0x043B, "se-NO"),
    (0x083B, "se-SE"),
    (0x0C3B, "se-FI"),
    (0x083C, "ga-IE"),
    (0x043E, "ms-MY"),
    (0x083E, "ms-BN"),
    (0x043F, "kk-KZ"),
    (0x0440, "ky-KG"),
    (0x0441, "sw-KE"),
    (0x0442, "tk-TM"),
    (0x0443, "uz-Latn-UZ"),
    (0x0843, "uz-Cyrl-UZ"),
    (0x0444, "tt-RU"),
    (0x0445, "bn-IN"),
    (0x0845, "bn-BD"),
    (0x0446, "pa-IN"),
    (0x0447, "gu-IN"),
    (0x0448, "or-IN"),
    (0x0449, "ta-IN"),
    (0x044A, "te-IN"),
    (0x044B, "kn-IN"),
    (0x044C, "ml-IN"),
    (0x044D, "as-IN"),
    (0x044E, "mr-IN"),
    (0x044F, "sa-IN"),
    (0x0450, "mn-MN"),
    (0x0451, "bo-CN"),
    (0x0452, "cy-GB"),
    (0x0453, "km-KH"),
    (0x0454, "lo-LA"),
    (0x0455, "my-MM"),
    (0x0456, "gl-ES"),
    (0x0457, "kok-IN"),
    (0x045A, "syr-SY"),
    (0x045B, "si-LK"),
    (0x045E, "am-ET"),
    (0x0461, "ne-NP"),
    (0x0462, "fy-NL"),
    (0x0463, "ps-AF"),
    (0x0464, "fil-PH"),
    (0x0465, "dv-MV"),
    (0x0468, "ha-Latn-NG"),
    (0x046A, "yo-NG"),
    (0x046D, "ba-RU"),
    (0x046E, "lb-LU"),
    (0x046F, "kl-GL"),
    (0x0470, "ig-NG"),
    (0x047E, "br-FR"),
    (0x0480, "ug-CN"),
    (0x0481, "mi-NZ"),
    (0x0482, "oc-FR"),
    (0x0483, "co-FR"),
    (0x0485, "sah-RU"),
    (0x0487, "rw-RW"),
    (0x0488, "wo-SN"),
    (0x048C, "prs-AF"),
    (0x0491, "gd-GB"),
];

/// The language a Windows language id names (`en-US`); `None` for "no language" (0, and 0x0400,
/// which Word writes for text that is not to be checked) and for an id not known. An id of a
/// known language in a country not known gives the language alone (`en`).
pub(crate) fn tag(lid: u16) -> Option<String> {
    if let Some((_, name)) = NAMES.iter().find(|(id, _)| *id == lid) {
        return Some((*name).to_string());
    }
    // The low ten bits name the language, the rest the country it is written in.
    let primary = lid & 0x03FF;
    if primary == 0 || lid >> 10 == 0 {
        return None;
    }
    let (_, name) = NAMES.iter().find(|(id, _)| id & 0x03FF == primary)?;
    name.split('-').next().map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::tag;

    #[test]
    fn a_language_id_names_its_language() {
        assert_eq!(tag(0x0409).as_deref(), Some("en-US"));
        assert_eq!(tag(0x040C).as_deref(), Some("fr-FR"));
        assert_eq!(tag(0x0C0A).as_deref(), Some("es-ES"));
        assert_eq!(tag(0x0411).as_deref(), Some("ja-JP"));
        // English of a country not in the table is still English
        assert_eq!(tag(0x2409).as_deref(), Some("en"));
        // no language, "not checked", a language alone and a language not known
        assert_eq!(tag(0), None);
        assert_eq!(tag(0x0400), None);
        assert_eq!(tag(0x0009), None);
        assert_eq!(tag(0x04FF), None);
    }

    #[test]
    fn every_id_is_in_the_table_once() {
        let mut ids: Vec<u16> = super::NAMES.iter().map(|(id, _)| *id).collect();
        ids.sort_unstable();
        let n = ids.len();
        ids.dedup();
        assert_eq!(ids.len(), n);
    }
}
