//! Regional formats for showing values in the data grid: date and time patterns and the decimal and digit-group
//! separators. Values come from the database in one fixed form (dates as `YYYY-MM-DD HH:MI:SS`, numbers with a `.`);
//! they are kept, edited, saved and copied as CSV in that form, and only shown (and copied as tab-separated text, for
//! spreadsheets) in the chosen format.
use serde::{Deserialize, Serialize};
use std::borrow::Cow;

/// What a result column holds, as far as formatting cares.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ColKind {
    #[default]
    Other,
    Number,
    Date,
    /// TIMESTAMP, TIMESTAMP WITH (LOCAL) TIME ZONE: fractional seconds and a time zone may follow the time.
    Timestamp,
    /// BLOB: the cell holds the value's size in bytes; its content is read with a `LobReq`.
    Blob,
    /// CLOB, NCLOB: the cell holds the whole text; long texts are edited in the BLOB viewer's window.
    Clob,
}

/// A ready-made set of formats.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Preset {
    /// From the operating system's (or the browser's) language and region.
    #[default]
    System,
    /// As the database sends them: 2026-11-20 14:05:09, 1234.5.
    Iso,
    /// 20.11.2026 14:05:09, 1234,5 (most of Central and Eastern Europe).
    DayMonthYearDot,
    /// 20/11/2026 14:05:09 (United Kingdom, France, Spain, Italy...).
    DayMonthYearSlash,
    /// 11/20/2026 2:05:09 PM, 1234.5 (United States).
    MonthDayYear,
    /// The fields as edited.
    Custom,
}

impl Preset {
    pub const ALL: [Preset; 6] = [Preset::System, Preset::Iso, Preset::DayMonthYearDot, Preset::DayMonthYearSlash,
        Preset::MonthDayYear, Preset::Custom];

    pub fn label(self) -> &'static str {
        match self {
            Preset::System => "From the system",
            Preset::Iso => "ISO 8601 (2026-11-20)",
            Preset::DayMonthYearDot => "Day.Month.Year (20.11.2026)",
            Preset::DayMonthYearSlash => "Day/Month/Year (20/11/2026)",
            Preset::MonthDayYear => "Month/Day/Year (11/20/2026)",
            Preset::Custom => "Custom",
        }
    }
}

/// The formats the grid shows values in.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Regional {
    pub preset: Preset,
    /// Date pattern: YYYY, YY, MM, DD; other characters are shown as they are.
    pub date: String,
    /// Time pattern: HH24, HH (12-hour), MI, SS, AM; other characters are shown as they are.
    pub time: String,
    /// Decimal separator of numbers.
    pub decimal: String,
    /// Separator between groups of three digits (thousands); empty for none.
    pub group: String,
    /// A DATE whose time is 00:00:00 is shown without the time.
    pub hide_midnight: bool,
    /// The Oracle session's language and territory (NLS_LANGUAGE, NLS_TERRITORY, like DBeaver's settings or NLS_LANG);
    /// empty: the database's default. They decide how Oracle itself turns dates and numbers into text (TO_CHAR,
    /// TRIM(date), date || ''), how text sorts, and the language of its messages.
    pub nls_language: String,
    pub nls_territory: String,
}

impl Default for Regional {
    fn default() -> Self { Regional::preset(Preset::System, None) }
}

impl Regional {
    /// The formats of a preset. For `System`, `locale` is the system's language tag ("uk-UA", "en_US.UTF-8");
    /// unknown or missing, it means ISO.
    pub fn preset(preset: Preset, locale: Option<&str>) -> Regional {
        let (date, time, decimal) = match preset {
            Preset::System => return Regional { preset, ..Regional::preset(for_locale(locale), None) },
            Preset::Iso | Preset::Custom => ("YYYY-MM-DD", "HH24:MI:SS", "."),
            Preset::DayMonthYearDot => ("DD.MM.YYYY", "HH24:MI:SS", ","),
            Preset::DayMonthYearSlash => ("DD/MM/YYYY", "HH24:MI:SS", ","),
            Preset::MonthDayYear => ("MM/DD/YYYY", "HH:MI:SS AM", "."),
        };
        Regional { preset, date: date.into(), time: time.into(), decimal: decimal.into(), group: String::new(), hide_midnight: false,
            nls_language: String::new(), nls_territory: String::new() }
    }

    /// The same formats with the fields of a preset filled in again (they are kept as edited for Custom).
    pub fn resolved(&self, locale: Option<&str>) -> Regional {
        if self.preset == Preset::Custom { return self.clone(); }
        Regional { group: self.group.clone(), hide_midnight: self.hide_midnight, nls_language: self.nls_language.clone(),
            nls_territory: self.nls_territory.clone(), ..Regional::preset(self.preset, locale) }
    }

    /// A value as shown in the grid.
    pub fn show<'a>(&self, raw: &'a str, kind: ColKind) -> Cow<'a, str> {
        match kind {
            ColKind::Number => self.number(raw).map_or(Cow::Borrowed(raw), Cow::Owned),
            ColKind::Date | ColKind::Timestamp => self.datetime(raw, kind).map_or(Cow::Borrowed(raw), Cow::Owned),
            ColKind::Other | ColKind::Blob | ColKind::Clob => Cow::Borrowed(raw),
        }
    }

    fn number(&self, raw: &str) -> Option<String> {
        if self.decimal == "." && self.group.is_empty() { return None; }
        let (sign, digits) = match raw.strip_prefix('-') { Some(d) => ("-", d), None => ("", raw) };
        let (int, frac) = match digits.split_once('.') { Some((i, f)) => (i, Some(f)), None => (digits, None) };
        // only plain decimals: 1.5E+20, NaN or Inf are left as they are
        if !int.bytes().all(|b| b.is_ascii_digit()) || !frac.is_none_or(|f| f.bytes().all(|b| b.is_ascii_digit())) { return None; }
        let int = if int.is_empty() { "0" } else { int };
        let mut out = String::from(sign);
        for (i, ch) in int.chars().enumerate() {
            if i > 0 && (int.len() - i) % 3 == 0 { out.push_str(&self.group); }
            out.push(ch);
        }
        if let Some(f) = frac { out.push_str(&self.decimal); out.push_str(f); }
        Some(out)
    }

    fn datetime(&self, raw: &str, kind: ColKind) -> Option<String> {
        // YYYY-MM-DD HH:MI:SS[.fff][ +HH:MI]
        let (date, rest) = raw.split_once(' ')?;
        let mut d = date.split('-');
        let (y, mo, da) = (d.next()?, d.next()?, d.next()?);
        if d.next().is_some() || y.parse::<u32>().is_err() { return None; } // a BC year comes with a minus: as it is
        let (clock, tz) = match rest.split_once(' ') { Some((c, z)) => (c, Some(z)), None => (rest, None) };
        let (hms, frac) = match clock.split_once('.') { Some((h, f)) => (h, Some(f)), None => (clock, None) };
        let mut t = hms.split(':');
        let (h, mi, s) = (t.next()?, t.next()?, t.next()?);
        let num = |v: &str| v.parse::<u32>().ok();
        let (mo, da, h, mi, s) = (num(mo)?, num(da)?, num(h)?, num(mi)?, num(s)?);
        let mut out = pattern(&self.date, |tok| match tok {
            "YYYY" => Some(y.to_string()),
            "YY" => Some(y[y.len().saturating_sub(2)..].to_string()),
            "MM" => Some(format!("{mo:02}")),
            "DD" => Some(format!("{da:02}")),
            _ => None,
        });
        let midnight = h == 0 && mi == 0 && s == 0 && frac.is_none();
        if !(kind == ColKind::Date && midnight && self.hide_midnight) && !self.time.is_empty() {
            let h12 = if h % 12 == 0 { 12 } else { h % 12 };
            let time = pattern(&self.time, |tok| match tok {
                "HH24" => Some(format!("{h:02}")),
                "HH" | "HH12" => Some(h12.to_string()),
                "MI" => Some(format!("{mi:02}")),
                // fractional seconds go right after the seconds
                "SS" => Some(match frac { Some(f) => format!("{s:02}{}{f}", self.decimal), None => format!("{s:02}") }),
                "AM" | "PM" => Some(if h < 12 { "AM" } else { "PM" }.to_string()),
                _ => None,
            });
            out.push(' ');
            out.push_str(&time);
        }
        if let Some(z) = tz { out.push(' '); out.push_str(z); }
        Some(out)
    }
}

/// A pattern with its tokens (longest first) replaced; other characters are kept.
fn pattern(p: &str, value: impl Fn(&str) -> Option<String>) -> String {
    const TOKENS: [&str; 11] = ["YYYY", "HH24", "HH12", "YY", "MM", "DD", "HH", "MI", "SS", "AM", "PM"];
    let mut out = String::new();
    let mut rest = p;
    'outer: while !rest.is_empty() {
        for tok in TOKENS {
            if rest.len() >= tok.len() && rest[..tok.len()].eq_ignore_ascii_case(tok) {
                if let Some(v) = value(tok) {
                    out.push_str(&v);
                    rest = &rest[tok.len()..];
                    continue 'outer;
                }
            }
        }
        let ch = rest.chars().next().unwrap();
        out.push(ch);
        rest = &rest[ch.len_utf8()..];
    }
    out
}

/// The preset that suits a language tag ("uk-UA", "en_US.UTF-8", "de"): by its region when it has one, else by its
/// language.
pub fn for_locale(locale: Option<&str>) -> Preset {
    let Some(l) = locale else { return Preset::Iso };
    let l = l.split(['.', '@']).next().unwrap_or("");
    let mut parts = l.split(['-', '_']);
    let lang = parts.next().unwrap_or("").to_ascii_lowercase();
    // the region is the two-letter (or three-digit) part; a script part such as "Latn" is skipped
    let region = parts.find(|p| p.len() == 2 || p.len() == 3 && p.bytes().all(|b| b.is_ascii_digit()))
        .map(|r| r.to_ascii_uppercase());
    const MDY: &[&str] = &["US", "PH", "FM", "MH", "PW"];
    const YMD: &[&str] = &["CN", "JP", "KR", "TW", "HU", "LT", "SE", "CA", "MN", "IR", "ZA"];
    const DOT: &[&str] = &["UA", "RU", "BY", "DE", "AT", "CH", "PL", "CZ", "SK", "FI", "NO", "DK", "TR", "RO", "BG",
        "RS", "HR", "SI", "BA", "ME", "MK", "EE", "LV", "KZ", "UZ", "AZ", "GE", "AM", "IS", "LI", "LU", "MD"];
    match region.as_deref() {
        Some(r) if MDY.contains(&r) => Preset::MonthDayYear,
        Some(r) if YMD.contains(&r) => Preset::Iso,
        Some(r) if DOT.contains(&r) => Preset::DayMonthYearDot,
        Some("C" | "POSIX") | None => match lang.as_str() {
            "uk" | "ru" | "be" | "de" | "pl" | "cs" | "sk" | "fi" | "nb" | "nn" | "no" | "da" | "tr" | "ro" | "bg"
            | "sr" | "hr" | "sl" | "et" | "lv" | "kk" => Preset::DayMonthYearDot,
            "fr" | "es" | "it" | "pt" | "nl" | "el" | "ca" | "ga" | "cy" => Preset::DayMonthYearSlash,
            "en" => Preset::MonthDayYear,
            _ => Preset::Iso,
        },
        Some(_) => Preset::DayMonthYearSlash,
    }
}

/// Oracle languages (NLS_LANGUAGE) and territories (NLS_TERRITORY) offered in the settings, with the language codes
/// and regions they match; any other name Oracle knows can be typed.
pub const NLS_LANGUAGES: &[(&str, &str)] = &[
    ("en", "AMERICAN"), ("en-GB", "ENGLISH"), ("uk", "UKRAINIAN"), ("ru", "RUSSIAN"), ("de", "GERMAN"), ("fr", "FRENCH"),
    ("es", "SPANISH"), ("it", "ITALIAN"), ("pl", "POLISH"), ("pt", "PORTUGUESE"), ("pt-BR", "BRAZILIAN PORTUGUESE"),
    ("nl", "DUTCH"), ("cs", "CZECH"), ("sk", "SLOVAK"), ("hu", "HUNGARIAN"), ("ro", "ROMANIAN"), ("bg", "BULGARIAN"),
    ("tr", "TURKISH"), ("el", "GREEK"), ("sv", "SWEDISH"), ("fi", "FINNISH"), ("da", "DANISH"), ("nb", "NORWEGIAN"),
    ("no", "NORWEGIAN"), ("lt", "LITHUANIAN"), ("lv", "LATVIAN"), ("et", "ESTONIAN"), ("hr", "CROATIAN"),
    ("sl", "SLOVENIAN"), ("kk", "KAZAKH"), ("ja", "JAPANESE"), ("zh", "SIMPLIFIED CHINESE"), ("ko", "KOREAN"),
];
pub const NLS_TERRITORIES: &[(&str, &str)] = &[
    ("US", "AMERICA"), ("GB", "UNITED KINGDOM"), ("UA", "UKRAINE"), ("DE", "GERMANY"), ("AT", "AUSTRIA"),
    ("CH", "SWITZERLAND"), ("FR", "FRANCE"), ("BE", "BELGIUM"), ("ES", "SPAIN"), ("IT", "ITALY"), ("PL", "POLAND"),
    ("PT", "PORTUGAL"), ("BR", "BRAZIL"), ("NL", "THE NETHERLANDS"), ("CZ", "CZECH REPUBLIC"), ("SK", "SLOVAKIA"),
    ("HU", "HUNGARY"), ("RO", "ROMANIA"), ("BG", "BULGARIA"), ("TR", "TURKEY"), ("GR", "GREECE"), ("SE", "SWEDEN"),
    ("FI", "FINLAND"), ("DK", "DENMARK"), ("NO", "NORWAY"), ("LT", "LITHUANIA"), ("LV", "LATVIA"), ("EE", "ESTONIA"),
    ("HR", "CROATIA"), ("SI", "SLOVENIA"), ("KZ", "KAZAKHSTAN"), ("CA", "CANADA"), ("AU", "AUSTRALIA"),
    ("IE", "IRELAND"), ("IN", "INDIA"), ("JP", "JAPAN"), ("CN", "CHINA"), ("KR", "KOREA"),
];

/// The Oracle language and territory for a language tag ("uk-UA", "en_US.UTF-8"); empty where there is no match.
pub fn nls_for_locale(locale: Option<&str>) -> (String, String) {
    let Some(l) = locale else { return Default::default() };
    let l = l.split(['.', '@']).next().unwrap_or("");
    let mut parts = l.split(['-', '_']);
    let lang = parts.next().unwrap_or("").to_ascii_lowercase();
    let region = parts.find(|p| p.len() == 2).map(|r| r.to_ascii_uppercase()).unwrap_or_default();
    let tagged = format!("{lang}-{region}");
    let language = NLS_LANGUAGES.iter().find(|(k, _)| *k == tagged).or_else(|| NLS_LANGUAGES.iter().find(|(k, _)| *k == lang))
        .map_or("", |(_, v)| v);
    let territory = NLS_TERRITORIES.iter().find(|(k, _)| *k == region).map_or("", |(_, v)| v);
    (language.to_string(), territory.to_string())
}

/// A language or territory name that can go into ALTER SESSION: letters, spaces and a few signs Oracle uses in them.
pub fn valid_nls_name(n: &str) -> bool {
    !n.trim().is_empty() && n.chars().all(|c| c.is_ascii_alphabetic() || c == ' ' || c == '.' || c == '-')
}

#[cfg(test)]
mod tests {
    #[test]
    fn nls_names() {
        use super::*;
        assert_eq!(nls_for_locale(Some("uk_UA.UTF-8")), ("UKRAINIAN".into(), "UKRAINE".into()));
        assert_eq!(nls_for_locale(Some("en-GB")), ("ENGLISH".into(), "UNITED KINGDOM".into()));
        assert_eq!(nls_for_locale(Some("ru-UA")), ("RUSSIAN".into(), "UKRAINE".into()));
        assert_eq!(nls_for_locale(Some("uk")), ("UKRAINIAN".into(), String::new()));
        assert!(valid_nls_name("UNITED KINGDOM"));
        assert!(!valid_nls_name("X' NLS_SORT='Y"));
    }

    use super::*;

    #[test]
    fn locales() {
        assert_eq!(for_locale(Some("uk_UA.UTF-8")), Preset::DayMonthYearDot);
        assert_eq!(for_locale(Some("en-US")), Preset::MonthDayYear);
        assert_eq!(for_locale(Some("en-GB")), Preset::DayMonthYearSlash);
        assert_eq!(for_locale(Some("sr-Latn-RS")), Preset::DayMonthYearDot);
        assert_eq!(for_locale(Some("ja-JP")), Preset::Iso);
        assert_eq!(for_locale(Some("de")), Preset::DayMonthYearDot);
        assert_eq!(for_locale(Some("C")), Preset::Iso);
        assert_eq!(for_locale(None), Preset::Iso);
    }

    #[test]
    fn values() {
        let ua = Regional::preset(Preset::System, Some("uk-UA"));
        assert_eq!(ua.show("2026-11-20 14:05:09", ColKind::Date), "20.11.2026 14:05:09");
        assert_eq!(ua.show("2026-11-20 14:05:09.123456", ColKind::Timestamp), "20.11.2026 14:05:09,123456");
        assert_eq!(ua.show("2026-11-20 14:05:09.5 +02:00", ColKind::Timestamp), "20.11.2026 14:05:09,5 +02:00");
        assert_eq!(ua.show("2026-11-20 05:01:05.25", ColKind::Timestamp), "20.11.2026 05:01:05,25");
        assert_eq!(ua.show("-1234.5", ColKind::Number), "-1234,5");
        assert_eq!(ua.show("1.5E+20", ColKind::Number), "1.5E+20");
        assert_eq!(ua.show("text 1.5", ColKind::Other), "text 1.5");
        let us = Regional { group: ",".into(), hide_midnight: true, ..Regional::preset(Preset::MonthDayYear, None) };
        assert_eq!(us.show("2026-11-20 00:00:00", ColKind::Date), "11/20/2026");
        assert_eq!(us.show("2026-11-20 00:00:00", ColKind::Timestamp), "11/20/2026 12:00:00 AM");
        assert_eq!(us.show("2026-11-20 14:05:09", ColKind::Date), "11/20/2026 2:05:09 PM");
        assert_eq!(us.show("1234567.25", ColKind::Number), "1,234,567.25");
        assert_eq!(us.show("123", ColKind::Number), "123");
        let iso = Regional::preset(Preset::Iso, None);
        assert_eq!(iso.show("2026-11-20 14:05:09", ColKind::Date), "2026-11-20 14:05:09");
        assert_eq!(iso.show("-12.5", ColKind::Number), "-12.5");
        let custom = Regional { preset: Preset::Custom, date: "YY/MM/DD".into(), time: "HH24.MI".into(), ..iso };
        assert_eq!(custom.show("2026-01-02 03:04:05", ColKind::Date), "26/01/02 03.04");
        assert_eq!(custom.show("-4712-01-01 00:00:00", ColKind::Date), "-4712-01-01 00:00:00");
    }
}
