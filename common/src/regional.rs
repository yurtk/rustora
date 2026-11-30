//! Regional formats for showing values in the data grid: date and time patterns and the decimal and digit-group
//! separators. Values come from the database in one fixed form (dates as `YYYY-MM-DD HH:MI:SS`, numbers with a `.`);
//! they are kept, saved and copied as CSV in that form, and shown (and copied as tab-separated text, for
//! spreadsheets) and edited in the chosen format.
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

impl Regional {
    /// A value typed in the regional format, in the grid's own form (`20.11.2026 14:05` → `2026-11-20 14:05:00`,
    /// `1 234,5` → `1234.5`); None when it is not in that format (it is then taken as typed: the database's form
    /// works too).
    pub fn parse(&self, text: &str, kind: ColKind) -> Option<String> {
        let t = text.trim();
        match kind {
            ColKind::Number => self.parse_number(t),
            ColKind::Date | ColKind::Timestamp => self.parse_datetime(t, kind),
            ColKind::Other | ColKind::Blob | ColKind::Clob => None,
        }
    }

    /// The text a value is edited as: as shown, when it reads back as the same value; else as stored.
    pub fn edit_text(&self, raw: &str, kind: ColKind) -> String {
        let shown = self.show(raw, kind);
        if shown != raw && self.parse(&shown, kind).as_deref() == Some(raw) { shown.into_owned() } else { raw.to_string() }
    }

    fn parse_number(&self, t: &str) -> Option<String> {
        if self.decimal == "." && self.group.is_empty() { return None; }
        let mut s = t.to_string();
        // a space group separator may come typed as any space
        if !self.group.is_empty() {
            s = s.replace(&self.group, "");
            if self.group.trim().is_empty() { s.retain(|ch| !ch.is_whitespace()); }
        }
        if self.decimal != "." { s = s.replace(&self.decimal, "."); }
        let digits = s.strip_prefix(['-', '+']).unwrap_or(&s);
        let (int, frac) = match digits.split_once('.') { Some((i, f)) => (i, f), None => (digits, "") };
        let plain = |p: &str| p.bytes().all(|b| b.is_ascii_digit());
        (!int.is_empty() || !frac.is_empty()).then_some(())?;
        (plain(int) && plain(frac)).then(|| s.strip_prefix('+').unwrap_or(&s).to_string())
    }

    fn parse_datetime(&self, t: &str, kind: ColKind) -> Option<String> {
        let mut v = Fields::default();
        let rest = fields(&self.date, t, &mut v, &self.decimal)?;
        let rest = rest.trim_start();
        let rest = if rest.is_empty() || self.time.is_empty() || v.matched_time {
            rest
        } else {
            // the seconds may be left out, and the whole time (midnight); what follows is then a time zone, or nothing
            let short = self.time.replace(":SS", "").replace(":ss", "");
            match fields(&self.time, rest, &mut v, &self.decimal).or_else(|| fields(&short, rest, &mut v, &self.decimal)) {
                Some(r) => r,
                None => { v.hour = None; v.minute = None; v.second = None; v.pm = None; rest }
            }
        };
        let tz = rest.trim();
        // a time zone only after a TIMESTAMP: an offset (+02:00) or a region (Europe/Kyiv, UTC)
        let zone = tz.starts_with(['+', '-']) || tz.chars().all(|c| c.is_ascii_alphabetic() || "/_".contains(c));
        if !tz.is_empty() && !(kind == ColKind::Timestamp && zone) { return None; }
        let (y, mo, d) = (v.year?, v.month?, v.day?);
        let mut h = v.hour.unwrap_or(0);
        if let Some(pm) = v.pm {
            if !(1..=12).contains(&h) { return None; }
            h = h % 12 + if pm { 12 } else { 0 };
        }
        let (mi, s) = (v.minute.unwrap_or(0), v.second.unwrap_or(0));
        if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || s > 59 { return None; }
        let mut out = format!("{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}:{s:02}");
        if let Some(f) = v.fraction.clone().filter(|_| kind == ColKind::Timestamp) { out.push('.'); out.push_str(&f); }
        else if v.fraction.is_some() { return None; } // a DATE has no fractional seconds
        if !tz.is_empty() { out.push(' '); out.push_str(tz); }
        Some(out)
    }
}

/// The parts of a date and time read from text.
#[derive(Default)]
struct Fields {
    year: Option<u32>,
    month: Option<u32>,
    day: Option<u32>,
    hour: Option<u32>,
    minute: Option<u32>,
    second: Option<u32>,
    fraction: Option<String>,
    /// Some(true) for PM, when the pattern has AM / PM.
    pm: Option<bool>,
    /// The date pattern had time fields too.
    matched_time: bool,
}

/// Reads `text` by a pattern (its tokens as in `pattern`; other characters must be there as they are, a space
/// matching any run of spaces); returns the text after it.
fn fields<'t>(p: &str, text: &'t str, v: &mut Fields, decimal: &str) -> Option<&'t str> {
    const TOKENS: [&str; 11] = ["YYYY", "HH24", "HH12", "YY", "MM", "DD", "HH", "MI", "SS", "AM", "PM"];
    let mut rest = text;
    let mut p = p;
    // up to `max` digits
    let num = |rest: &mut &'t str, max: usize| -> Option<u32> {
        let n = rest.bytes().take(max).take_while(u8::is_ascii_digit).count();
        if n == 0 { return None; }
        let (d, r) = rest.split_at(n);
        *rest = r;
        d.parse().ok()
    };
    'outer: while !p.is_empty() {
        for tok in TOKENS {
            if p.len() >= tok.len() && p[..tok.len()].eq_ignore_ascii_case(tok) {
                p = &p[tok.len()..];
                match tok {
                    "YYYY" => v.year = Some(num(&mut rest, 4)?),
                    "YY" => v.year = Some(num(&mut rest, 2).map(|y| if y < 50 { 2000 + y } else { 1900 + y })?),
                    "MM" => v.month = Some(num(&mut rest, 2)?),
                    "DD" => v.day = Some(num(&mut rest, 2)?),
                    "HH24" | "HH" | "HH12" => {
                        v.hour = Some(num(&mut rest, 2)?);
                        v.matched_time = true;
                    }
                    "MI" => v.minute = Some(num(&mut rest, 2)?),
                    "SS" => {
                        v.second = Some(num(&mut rest, 2)?);
                        // fractional seconds right after the seconds
                        if let Some(r) = rest.strip_prefix(decimal).or_else(|| rest.strip_prefix('.')) {
                            let n = r.bytes().take_while(u8::is_ascii_digit).count();
                            if n > 0 { v.fraction = Some(r[..n].to_string()); rest = &r[n..]; }
                        }
                    }
                    _ => {
                        // AM / PM
                        let up = rest.get(..2).map(str::to_ascii_uppercase);
                        v.pm = Some(match up.as_deref() { Some("AM") => false, Some("PM") => true, _ => return None });
                        rest = &rest[2..];
                    }
                }
                continue 'outer;
            }
        }
        let ch = p.chars().next().unwrap();
        p = &p[ch.len_utf8()..];
        if ch.is_whitespace() {
            let trimmed = rest.trim_start();
            if trimmed.len() == rest.len() { return None; }
            rest = trimmed;
        } else {
            rest = rest.strip_prefix(ch)?;
        }
    }
    Some(rest)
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

/// `2026-11-30`, `2026-11-30 14:05` or `2026-11-30 14:05:09[.fff]` (the grid's form of a date): year, month, day,
/// hour, minute, second.
pub fn date_parts(d: &str) -> Option<(i32, u32, u32, u32, u32, u32)> {
    let (date, time) = d.split_once([' ', 'T']).unwrap_or((d, "0:0:0"));
    let mut ymd = date.split('-').map(|x| x.parse::<u32>().ok());
    let (y, mo, da) = (ymd.next()??, ymd.next()??, ymd.next()??);
    if ymd.next().is_some() { return None; }
    let time = time.split(['.', ' ']).next().unwrap_or("");
    let mut hms = time.split(':').map(|x| x.parse::<u32>().ok());
    let (h, mi, s) = (hms.next()??, hms.next().flatten().unwrap_or(0), hms.next().flatten().unwrap_or(0));
    Some((y as i32, mo, da, h, mi, s))
}

#[cfg(test)]
mod tests {
    #[test]
    fn date_parts_of_values() {
        use super::date_parts;
        assert_eq!(date_parts("2026-11-30"), Some((2026, 11, 30, 0, 0, 0)));
        assert_eq!(date_parts("2026-11-30 14:05"), Some((2026, 11, 30, 14, 5, 0)));
        assert_eq!(date_parts("2026-11-30 14:05:09.5"), Some((2026, 11, 30, 14, 5, 9)));
        assert_eq!(date_parts("30.11.2026"), None);
        assert_eq!(date_parts("TRUNC(SYSDATE)"), None);
    }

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

    #[test]
    fn typed_values() {
        let ua = Regional { group: " ".into(), ..Regional::preset(Preset::DayMonthYearDot, None) };
        let p = |r: &Regional, t: &str, k| r.parse(t, k);
        assert_eq!(p(&ua, "20.11.2026 14:05:09", ColKind::Date).as_deref(), Some("2026-11-20 14:05:09"));
        assert_eq!(p(&ua, "20.11.2026", ColKind::Date).as_deref(), Some("2026-11-20 00:00:00"));
        assert_eq!(p(&ua, "1.2.2026 9:05", ColKind::Date).as_deref(), Some("2026-02-01 09:05:00"));
        assert_eq!(p(&ua, "1.2.2026 9:05:00", ColKind::Date).as_deref(), Some("2026-02-01 09:05:00"));
        assert_eq!(p(&ua, "20.11.2026 14:05:09,25", ColKind::Timestamp).as_deref(), Some("2026-11-20 14:05:09.25"));
        assert_eq!(p(&ua, "20.11.2026 14:05:09,5 +02:00", ColKind::Timestamp).as_deref(), Some("2026-11-20 14:05:09.5 +02:00"));
        assert_eq!(p(&ua, "2026-11-20 14:05:09", ColKind::Date), None); // as stored: taken as typed
        assert_eq!(p(&ua, "32.11.2026", ColKind::Date), None);
        assert_eq!(p(&ua, "20.11.2026 x", ColKind::Date), None);
        assert_eq!(p(&ua, "1 234 567,25", ColKind::Number).as_deref(), Some("1234567.25"));
        assert_eq!(p(&ua, "-0,5", ColKind::Number).as_deref(), Some("-0.5"));
        assert_eq!(p(&ua, ",5", ColKind::Number).as_deref(), Some(".5"));
        assert_eq!(p(&ua, "1,2,3", ColKind::Number), None);
        assert_eq!(p(&ua, "abc", ColKind::Number), None);
        let us = Regional { group: ",".into(), ..Regional::preset(Preset::MonthDayYear, None) };
        assert_eq!(p(&us, "11/20/2026 2:05:09 PM", ColKind::Date).as_deref(), Some("2026-11-20 14:05:09"));
        assert_eq!(p(&us, "11/20/2026 12:00:00 am", ColKind::Date).as_deref(), Some("2026-11-20 00:00:00"));
        assert_eq!(p(&us, "1,234.5", ColKind::Number).as_deref(), Some("1234.5"));
        assert_eq!(p(&us, "11/20/2026 2:05 PM", ColKind::Date).as_deref(), Some("2026-11-20 14:05:00"));
        let iso = Regional::preset(Preset::Iso, None);
        assert_eq!(p(&iso, "12.5", ColKind::Number), None); // the database's form already
        assert_eq!(p(&iso, "2026-11-20", ColKind::Date).as_deref(), Some("2026-11-20 00:00:00"));
        // edited as shown when that reads back the same
        assert_eq!(ua.edit_text("2026-11-20 14:05:09", ColKind::Date), "20.11.2026 14:05:09");
        assert_eq!(ua.edit_text("1234567.25", ColKind::Number), "1 234 567,25");
        assert_eq!(ua.edit_text("1.5E+20", ColKind::Number), "1.5E+20");
        let yy = Regional { preset: Preset::Custom, date: "DD.MM.YY".into(), ..ua.clone() };
        assert_eq!(yy.edit_text("1949-01-02 00:00:00", ColKind::Date), "1949-01-02 00:00:00"); // YY: 49 reads as 2049
        assert_eq!(yy.edit_text("1999-01-02 00:00:00", ColKind::Date), "02.01.99 00:00:00");
        let hide = Regional { hide_midnight: true, ..ua };
        assert_eq!(hide.edit_text("2026-11-20 00:00:00", ColKind::Date), "20.11.2026");
    }
}
