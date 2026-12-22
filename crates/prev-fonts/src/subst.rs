//! What to use when a font is not installed, and which fonts to try for a
//! character the font in use lacks.

use crate::names::normalize;

/// What a face looks like, roughly. Decides what stands in for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Sans,
    Serif,
    Mono,
    Script,
    Symbol,
    Other,
}

impl Kind {
    pub(crate) fn code(self) -> u8 {
        match self {
            Kind::Sans => 0,
            Kind::Serif => 1,
            Kind::Mono => 2,
            Kind::Script => 3,
            Kind::Symbol => 4,
            Kind::Other => 5,
        }
    }

    pub(crate) fn from_code(code: u8) -> Option<Kind> {
        Some(match code {
            0 => Kind::Sans,
            1 => Kind::Serif,
            2 => Kind::Mono,
            3 => Kind::Script,
            4 => Kind::Symbol,
            5 => Kind::Other,
            _ => return None,
        })
    }
}

/// Fonts drawn to the same metrics: text laid out in one fits in the other.
const METRIC_GROUPS: &[&[&str]] = &[
    &["Calibri", "Carlito"],
    &["Cambria", "Caladea"],
    &[
        "Arial",
        "Liberation Sans",
        "Arimo",
        "Helvetica",
        "Helvetica Neue",
    ],
    &["Times New Roman", "Liberation Serif", "Tinos", "Times"],
    &["Courier New", "Liberation Mono", "Cousine", "Courier"],
    &["Georgia", "Gelasio"],
    &["Comic Sans MS", "Comic Neue"],
    &["Impact", "Anton"],
];

/// Fonts close enough in width and looks to go before the stand-ins of a
/// kind, by the mean difference of their advances.
const NEAR: &[(&str, &[&str])] = &[
    (
        "Aptos Narrow",
        &["Calibri", "Carlito", "Source Sans 3", "Source Sans Pro"],
    ),
    (
        "Aptos Display",
        &["Source Sans 3", "Source Sans Pro", "Calibri", "Carlito"],
    ),
    ("Calibri", &["Source Sans 3", "Source Sans Pro"]),
];

/// Names that are alike enough in looks to stand for each other, by kind.
const HUMANIST_SANS: &[&str] = &[
    "aptos",
    "segoeui",
    "lucidagrande",
    "lucidasans",
    "inter",
    "tahoma",
    "verdana",
    "trebuchetms",
    "calibri",
    "opensans",
    "sourcesanspro",
    "sourcesans3",
    "lato",
    "roboto",
    "myriadpro",
    "gillsans",
    "frutiger",
    "optima",
    "candara",
    "corbel",
    "sanfrancisco",
    "sfprodisplay",
    "sfprotext",
    "helveticaneue",
    "avenir",
    "avenirnext",
    "futura",
    "montserrat",
    "poppins",
    "nunito",
    "ubuntu",
    "cantarell",
    "franklingothic",
    "dengxian",
    "yugothic",
];

const SERIF_NAMES: &[&str] = &[
    "palatino",
    "palatinolinotype",
    "bookantiqua",
    "centuryschoolbook",
    "century",
    "bookman",
    "bookmanoldstyle",
    "garamond",
    "baskerville",
    "didot",
    "bodoni",
    "constantia",
    "georgia",
    "minion",
    "minionpro",
    "sylfaen",
    "rockwell",
    "cambria",
    "perpetua",
    "caslon",
    "mincho",
    "simsun",
    "nsimsun",
    "mingliu",
    "batang",
    "hoeflertext",
    "charter",
    "sitka",
    "playfairdisplay",
    "merriweather",
    "lora",
    "timesnewroman",
    "times",
    "cochin",
];

const MONO_NAMES: &[&str] = &[
    "consolas",
    "menlo",
    "monaco",
    "lucidaconsole",
    "andalemono",
    "couriernew",
    "courier",
    "sfmono",
    "cascadiacode",
    "cascadiamono",
    "firacode",
    "jetbrainsmono",
    "sourcecodepro",
    "inconsolata",
    "ocra",
];

const SCRIPT_NAMES: &[&str] = &[
    "brushscriptmt",
    "lucidahandwriting",
    "segoescript",
    "segoeprint",
    "inkfree",
    "comicsansms",
    "zapfchancery",
    "applechancery",
    "snellroundhand",
    "bradleyhandit",
    "monotypecorsiva",
    "freestylescript",
    "kunstlerscript",
    "edwardianscripitc",
    "vladimirscript",
    "mistral",
    "pristina",
    "papyrus",
    "dancingscript",
    "patrickhand",
    "pacifico",
    "lobster",
];

const SYMBOL_NAMES: &[&str] = &[
    "wingdings",
    "wingdings2",
    "wingdings3",
    "webdings",
    "symbol",
    "zapfdingbats",
    "marlett",
    "dingbats",
    "emoji",
];

/// Stand-ins for each kind, in the order to try them.
const SANS_FIRST: &[&str] = &[
    "Segoe UI",
    "Arial",
    "Helvetica Neue",
    "Helvetica",
    "Liberation Sans",
    "Noto Sans",
    "DejaVu Sans",
    "Roboto",
    "Ubuntu",
    "Cantarell",
    "Open Sans",
    "Tahoma",
    "Verdana",
    "Calibri",
    "Carlito",
    "Arimo",
    "Lucida Grande",
];
const SERIF_FIRST: &[&str] = &[
    "Times New Roman",
    "Liberation Serif",
    "Tinos",
    "Georgia",
    "Gelasio",
    "Noto Serif",
    "DejaVu Serif",
    "Cambria",
    "Caladea",
    "Palatino Linotype",
    "Palatino",
    "Times",
];
const MONO_FIRST: &[&str] = &[
    "Consolas",
    "Cascadia Mono",
    "Courier New",
    "Liberation Mono",
    "Cousine",
    "DejaVu Sans Mono",
    "Menlo",
    "Monaco",
    "Noto Sans Mono",
    "Lucida Console",
    "Courier",
];
const SCRIPT_FIRST: &[&str] = &[
    "Segoe Script",
    "Brush Script MT",
    "Lucida Handwriting",
    "Segoe Print",
    "Ink Free",
    "Comic Sans MS",
    "Apple Chancery",
    "Zapfino",
];
const SYMBOL_FIRST: &[&str] = &[
    "Segoe UI Symbol",
    "Apple Symbols",
    "Noto Sans Symbols",
    "Noto Sans Symbols 2",
    "DejaVu Sans",
    "Symbola",
];

/// Other names for what is, by metrics, the same font.
pub(crate) fn metric_twins(family: &str) -> Vec<&'static str> {
    let key = normalize(family);
    METRIC_GROUPS
        .iter()
        .find(|group| group.iter().any(|name| normalize(name) == key))
        .map(|group| {
            group
                .iter()
                .copied()
                .filter(|name| normalize(name) != key)
                .collect()
        })
        .unwrap_or_default()
}

/// Installed fonts to try after the twins, best first.
pub(crate) fn near(family: &str) -> &'static [&'static str] {
    let key = normalize(family);
    NEAR.iter()
        .find(|(name, _)| normalize(name) == key)
        .map_or(&[], |(_, near)| near)
}

/// What an unknown family name is most likely to be like.
pub(crate) fn guess_kind(family: &str) -> Kind {
    let key = normalize(family);
    let has = |list: &[&str]| list.iter().any(|name| key.starts_with(name));
    let lower = family.to_lowercase();
    let word = |word: &str| {
        lower
            .split(|c: char| !c.is_alphanumeric())
            .any(|w| w == word)
    };
    if has(SYMBOL_NAMES) {
        Kind::Symbol
    } else if has(MONO_NAMES) || key.contains("mono") || word("code") || word("typewriter") {
        Kind::Mono
    } else if has(SCRIPT_NAMES)
        || [
            "script",
            "hand",
            "brush",
            "cursive",
            "calligraph",
            "chancery",
        ]
        .iter()
        .any(|hint| key.contains(hint))
    {
        Kind::Script
    } else if key.contains("sans") || has(HUMANIST_SANS) {
        Kind::Sans
    } else if has(SERIF_NAMES)
        || key.contains("serif")
        || key.contains("slab")
        || key.contains("antiqua")
        || key.contains("roman")
        || key.contains("mincho")
        || key.contains("ming")
        || key.contains("song")
    {
        Kind::Serif
    } else {
        Kind::Sans
    }
}

/// Installed fonts to try for a family of this kind, best first.
pub(crate) fn stand_ins(kind: Kind) -> &'static [&'static str] {
    match kind {
        Kind::Sans | Kind::Other => SANS_FIRST,
        Kind::Serif => SERIF_FIRST,
        Kind::Mono => MONO_FIRST,
        Kind::Script => SCRIPT_FIRST,
        Kind::Symbol => SYMBOL_FIRST,
    }
}

/// The writing systems fonts are told apart by here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Script {
    Latin,
    Greek,
    Cyrillic,
    Armenian,
    Hebrew,
    Arabic,
    Syriac,
    Devanagari,
    Bengali,
    Gurmukhi,
    Gujarati,
    Oriya,
    Tamil,
    Telugu,
    Kannada,
    Malayalam,
    Sinhala,
    Thai,
    Lao,
    Tibetan,
    Myanmar,
    Georgian,
    Ethiopic,
    Khmer,
    Han,
    /// Han as written in Taiwan and Hong Kong.
    HanTraditional,
    Kana,
    Hangul,
    Emoji,
    Symbols,
    Other,
}

/// The script a character belongs to, by block.
pub(crate) fn script_of(c: char) -> Script {
    let u = c as u32;
    match u {
        0x1F000..=0x1FAFF | 0xFE0F | 0x200D => Script::Emoji,
        0..=0x24F | 0x1E00..=0x1EFF | 0x2C60..=0x2C7F | 0xA720..=0xA7FF => Script::Latin,
        0x250..=0x2AF | 0x1D00..=0x1DBF => Script::Latin,
        0x370..=0x3FF | 0x1F00..=0x1FFF => Script::Greek,
        0x400..=0x52F | 0x1C80..=0x1C8F | 0x2DE0..=0x2DFF | 0xA640..=0xA69F => Script::Cyrillic,
        0x530..=0x58F => Script::Armenian,
        0x590..=0x5FF | 0xFB1D..=0xFB4F => Script::Hebrew,
        0x600..=0x6FF | 0x750..=0x77F | 0x8A0..=0x8FF | 0xFB50..=0xFDFF | 0xFE70..=0xFEFF => {
            Script::Arabic
        }
        0x700..=0x74F => Script::Syriac,
        0x900..=0x97F | 0xA8E0..=0xA8FF => Script::Devanagari,
        0x980..=0x9FF => Script::Bengali,
        0xA00..=0xA7F => Script::Gurmukhi,
        0xA80..=0xAFF => Script::Gujarati,
        0xB00..=0xB7F => Script::Oriya,
        0xB80..=0xBFF => Script::Tamil,
        0xC00..=0xC7F => Script::Telugu,
        0xC80..=0xCFF => Script::Kannada,
        0xD00..=0xD7F => Script::Malayalam,
        0xD80..=0xDFF => Script::Sinhala,
        0xE00..=0xE7F => Script::Thai,
        0xE80..=0xEFF => Script::Lao,
        0xF00..=0xFFF => Script::Tibetan,
        0x1000..=0x109F => Script::Myanmar,
        0x10A0..=0x10FF | 0x2D00..=0x2D2F => Script::Georgian,
        0x1100..=0x11FF | 0x3130..=0x318F | 0xAC00..=0xD7FF => Script::Hangul,
        0x1200..=0x139F => Script::Ethiopic,
        0x1780..=0x17FF => Script::Khmer,
        0x3040..=0x30FF | 0x31F0..=0x31FF | 0xFF66..=0xFF9F => Script::Kana,
        0x2E80..=0x2FDF | 0x3000..=0x303F | 0x3100..=0x312F | 0x3400..=0x4DBF => Script::Han,
        0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0xFE30..=0xFE4F | 0xFF00..=0xFFEF => Script::Han,
        0x20000..=0x2FA1F => Script::Han,
        0x2000..=0x2BFF | 0x1D400..=0x1D7FF => Script::Symbols,
        _ => Script::Other,
    }
}

fn noto(names: &mut Vec<String>, script: &str) {
    names.push(format!("Noto Sans {script}"));
    names.push(format!("Noto Serif {script}"));
}

/// Fonts to try first for text in this script, before looking at every font.
/// `serif` asks for a serif face where the script has them.
pub(crate) fn preferred(script: Script, serif: bool) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    let mut add = |list: &[&str]| names.extend(list.iter().map(|name| name.to_string()));
    match script {
        Script::Latin | Script::Greek | Script::Cyrillic => add(&[
            "Segoe UI",
            "Arial",
            "Helvetica Neue",
            "Noto Sans",
            "DejaVu Sans",
            "Liberation Sans",
            "Times New Roman",
        ]),
        Script::Armenian => add(&["Sylfaen", "Segoe UI", "Noto Sans Armenian"]),
        Script::Georgian => add(&["Sylfaen", "Segoe UI", "Noto Sans Georgian"]),
        Script::Hebrew => add(&[
            "Segoe UI",
            "Arial",
            "Tahoma",
            "Noto Sans Hebrew",
            "Arial Hebrew",
            "Times New Roman",
        ]),
        Script::Arabic | Script::Syriac => add(&[
            "Segoe UI",
            "Arial",
            "Tahoma",
            "Noto Sans Arabic",
            "Noto Naskh Arabic",
            "Geeza Pro",
            "Times New Roman",
        ]),
        Script::Devanagari => {
            add(&[
                "Nirmala UI",
                "Mangal",
                "Kohinoor Devanagari",
                "Devanagari Sangam MN",
            ]);
            noto(&mut names, "Devanagari");
        }
        Script::Bengali => {
            add(&["Nirmala UI", "Vrinda", "Bangla Sangam MN"]);
            noto(&mut names, "Bengali");
        }
        Script::Gurmukhi => {
            add(&["Nirmala UI", "Raavi", "Gurmukhi Sangam MN"]);
            noto(&mut names, "Gurmukhi");
        }
        Script::Gujarati => {
            add(&["Nirmala UI", "Shruti", "Gujarati Sangam MN"]);
            noto(&mut names, "Gujarati");
        }
        Script::Oriya => {
            add(&["Nirmala UI", "Kalinga", "Oriya Sangam MN"]);
            noto(&mut names, "Oriya");
        }
        Script::Tamil => {
            add(&["Nirmala UI", "Latha", "Tamil Sangam MN"]);
            noto(&mut names, "Tamil");
        }
        Script::Telugu => {
            add(&["Nirmala UI", "Gautami", "Telugu Sangam MN"]);
            noto(&mut names, "Telugu");
        }
        Script::Kannada => {
            add(&["Nirmala UI", "Tunga", "Kannada Sangam MN"]);
            noto(&mut names, "Kannada");
        }
        Script::Malayalam => {
            add(&["Nirmala UI", "Kartika", "Malayalam Sangam MN"]);
            noto(&mut names, "Malayalam");
        }
        Script::Sinhala => {
            add(&["Nirmala UI", "Iskoola Pota", "Sinhala Sangam MN"]);
            noto(&mut names, "Sinhala");
        }
        Script::Thai => {
            add(&[
                "Leelawadee UI",
                "Leelawadee",
                "Tahoma",
                "Thonburi",
                "Ayuthaya",
            ]);
            noto(&mut names, "Thai");
        }
        Script::Lao => {
            add(&["Leelawadee UI", "Lao UI", "DokChampa", "Lao Sangam MN"]);
            noto(&mut names, "Lao");
        }
        Script::Khmer => {
            add(&["Leelawadee UI", "Khmer UI", "DaunPenh", "Khmer Sangam MN"]);
            noto(&mut names, "Khmer");
        }
        Script::Myanmar => {
            add(&["Myanmar Text", "Myanmar Sangam MN"]);
            noto(&mut names, "Myanmar");
        }
        Script::Tibetan => {
            add(&["Microsoft Himalaya", "Kailasa"]);
            noto(&mut names, "Tibetan");
        }
        Script::Ethiopic => {
            add(&["Nyala", "Ebrima", "Kefa"]);
            noto(&mut names, "Ethiopic");
        }
        Script::HanTraditional => add(&[
            "Microsoft JhengHei",
            "PMingLiU",
            "MingLiU",
            "PingFang TC",
            "Heiti TC",
            "Songti TC",
            "Noto Sans CJK TC",
            "Noto Sans TC",
            "Source Han Sans TC",
        ]),
        Script::Han => {
            if serif {
                add(&["SimSun", "MingLiU", "Songti SC", "Noto Serif CJK SC"]);
            }
            add(&[
                "Microsoft YaHei",
                "Microsoft YaHei UI",
                "Yu Gothic",
                "Malgun Gothic",
                "PingFang SC",
                "Hiragino Sans GB",
                "Heiti SC",
                "Noto Sans CJK SC",
                "Noto Sans SC",
                "Source Han Sans SC",
                "WenQuanYi Micro Hei",
                "Microsoft JhengHei",
                "SimSun",
                "MS Gothic",
            ]);
        }
        Script::Kana => add(&[
            "Yu Gothic",
            "Meiryo",
            "MS Gothic",
            "Hiragino Sans",
            "Hiragino Kaku Gothic ProN",
            "Noto Sans CJK JP",
            "Noto Sans JP",
            "Yu Mincho",
            "MS Mincho",
        ]),
        Script::Hangul => add(&[
            "Malgun Gothic",
            "Gulim",
            "Batang",
            "Apple SD Gothic Neo",
            "Noto Sans CJK KR",
            "Noto Sans KR",
            "NanumGothic",
        ]),
        Script::Emoji => add(&[
            "Segoe UI Emoji",
            "Apple Color Emoji",
            "Noto Color Emoji",
            "Noto Emoji",
            "Twemoji Mozilla",
            "Segoe UI Symbol",
        ]),
        Script::Symbols => {
            // Daggers, minus signs and arrows are in most text fonts, which
            // match the text around them better than a symbol font does.
            if serif {
                add(&[
                    "Times New Roman",
                    "Georgia",
                    "Cambria",
                    "Liberation Serif",
                    "Noto Serif",
                ]);
            } else {
                add(&[
                    "Segoe UI",
                    "Arial",
                    "Calibri",
                    "Helvetica Neue",
                    "Noto Sans",
                    "DejaVu Sans",
                ]);
            }
            add(&[
                "Segoe UI Symbol",
                "Cambria Math",
                "Segoe UI",
                "Arial Unicode MS",
                "Apple Symbols",
                "Noto Sans Symbols",
                "Noto Sans Symbols 2",
                "Noto Sans Math",
                "DejaVu Sans",
                "Symbola",
                "Menlo",
            ]);
        }
        Script::Other => add(&[
            "Segoe UI Historic",
            "Segoe UI Symbol",
            "Noto Sans",
            "DejaVu Sans",
        ]),
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metric_twins_work_both_ways() {
        assert!(metric_twins("Calibri").contains(&"Carlito"));
        assert!(metric_twins("liberation sans").contains(&"Arial"));
        assert!(metric_twins("Aptos").is_empty());
    }

    #[test]
    fn guesses_kind_from_the_name() {
        assert_eq!(guess_kind("Aptos Display"), Kind::Sans);
        assert_eq!(guess_kind("Bookman Old Style"), Kind::Serif);
        assert_eq!(guess_kind("Acme Slab"), Kind::Serif);
        assert_eq!(guess_kind("Acme Mono"), Kind::Mono);
        assert_eq!(guess_kind("Acme Hand"), Kind::Script);
        assert_eq!(guess_kind("Wingdings 2"), Kind::Symbol);
        assert_eq!(guess_kind("Source Code Pro"), Kind::Mono);
        assert_eq!(guess_kind("Noto Sans Mono"), Kind::Mono);
    }

    #[test]
    fn finds_scripts() {
        assert_eq!(script_of('a'), Script::Latin);
        assert_eq!(script_of('宋'), Script::Han);
        assert_eq!(script_of('あ'), Script::Kana);
        assert_eq!(script_of('한'), Script::Hangul);
        assert_eq!(script_of('ש'), Script::Hebrew);
        assert_eq!(script_of('ก'), Script::Thai);
        assert_eq!(script_of('😀'), Script::Emoji);
        assert_eq!(script_of('→'), Script::Symbols);
    }
}
