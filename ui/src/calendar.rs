//! A calendar for picking the value of a DATE or TIMESTAMP cell: a month of days, the time, Today and Now. It works on
//! values in the grid's own form (`2026-11-20 14:05:09[.fff][ zone]`).

use crate::i18n::tr;
use eframe::egui::{self, vec2, Color32, Layout, RichText, Stroke};

#[derive(Clone, PartialEq, Debug)]
pub struct Calendar {
    /// The month shown.
    year: i32,
    month: u32,
    /// The date of the value.
    date: (i32, u32, u32),
    h: u32,
    mi: u32,
    s: u32,
    /// Fractional seconds and time zone of a timestamp, kept as they are (".25 +02:00").
    tail: String,
}

impl Calendar {
    /// Opens at a value in the grid's own form, or at today, midnight, when there is none.
    pub fn new(value: Option<&str>) -> Self {
        let (date, (h, mi, s), tail) = value.and_then(parse).unwrap_or((now().0, (0, 0, 0), String::new()));
        Calendar { year: date.0, month: date.1, date, h, mi, s, tail }
    }

    /// Draws the calendar; returns the value (in the grid's own form) when a day, Today or Now is clicked.
    pub fn show(&mut self, ui: &mut egui::Ui, sunday_first: bool) -> Option<String> {
        let mut picked = None;
        const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September",
            "October", "November", "December"];
        let month_name = |m: u32| tr(MONTHS[m as usize - 1]);
        ui.spacing_mut().item_spacing = vec2(2., 2.);
        // the month: years and months back and forward
        ui.horizontal(|ui| {
            let nav = |ui: &mut egui::Ui, text: &str, tip: &str| ui.add(egui::Button::new(text).min_size(vec2(22., 20.))).on_hover_text(tr(tip)).clicked();
            if nav(ui, "«", "Previous year") { self.year -= 1; }
            if nav(ui, "‹", "Previous month") { self.step(-1); }
            ui.allocate_ui_with_layout(vec2(7. * 30. - 4. * 24., 20.), Layout::centered_and_justified(egui::Direction::LeftToRight), |ui| {
                ui.label(RichText::new(format!("{} {}", month_name(self.month), self.year)).strong());
            });
            if nav(ui, "›", "Next month") { self.step(1); }
            if nav(ui, "»", "Next year") { self.year += 1; }
        });
        // the days, a week a row
        const DAYS: [&str; 7] = ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"];
        let first = if sunday_first { 6 } else { 0 }; // index into DAYS of the first column
        let today = now().0;
        let weak = ui.visuals().weak_text_color();
        egui::Grid::new("days").spacing(vec2(2., 2.)).min_col_width(28.).show(ui, |ui| {
            for i in 0..7 {
                let d = (first + i) % 7;
                let text = RichText::new(tr(DAYS[d])).small();
                ui.label(if d >= 5 { text.color(weak) } else { text });
            }
            ui.end_row();
            // Monday is 0
            let lead = (weekday(self.year, self.month, 1) + 7 - first) % 7;
            for _ in 0..lead { ui.label(""); }
            for day in 1..=days_in_month(self.year, self.month) {
                let this = (self.year, self.month, day);
                let mut text = RichText::new(day.to_string());
                if this == today { text = text.strong(); }
                let r = ui.add(egui::Button::selectable(this == self.date, text).min_size(vec2(28., 22.)));
                if this == today {
                    ui.painter().rect_stroke(r.rect.shrink(1.), 3., Stroke::new(1., ui.visuals().selection.stroke.color), egui::StrokeKind::Inside);
                }
                if r.clicked() {
                    self.date = this;
                    picked = Some(self.value());
                }
                if (lead + day as usize).is_multiple_of(7) { ui.end_row(); }
            }
        });
        ui.add_space(4.);
        ui.horizontal(|ui| {
            ui.label(tr("Time"));
            let part = |ui: &mut egui::Ui, v: &mut u32, max: u32| {
                ui.add(egui::DragValue::new(v).range(0..=max).speed(0.2).custom_formatter(|n, _| format!("{n:02}")));
            };
            part(ui, &mut self.h, 23);
            ui.label(":");
            part(ui, &mut self.mi, 59);
            ui.label(":");
            part(ui, &mut self.s, 59);
            // (right after the time: a right-aligned button would stretch the calendar to the window's width)
            ui.add_space(8.);
            if ui.button(tr("Today")).clicked() {
                self.date = today;
                (self.year, self.month) = (today.0, today.1);
                picked = Some(self.value());
            }
            if ui.button(tr("Now")).on_hover_text(tr("Today, at the current time")).clicked() {
                self.set_now(now());
                picked = Some(self.value());
            }
        });
        ui.label(RichText::new(tr("Click a day to use it with this time")).small().color(Color32::GRAY));
        picked
    }

    /// The date and time given, without fractions of a second or a time zone (the database's session has the user's).
    fn set_now(&mut self, (date, (h, mi, s)): ((i32, u32, u32), (u32, u32, u32))) {
        (self.date, self.year, self.month, self.h, self.mi, self.s) = (date, date.0, date.1, h, mi, s);
        self.tail.clear();
    }

    fn step(&mut self, by: i32) {
        let m = self.year * 12 + self.month as i32 - 1 + by;
        (self.year, self.month) = (m.div_euclid(12), m.rem_euclid(12) as u32 + 1);
    }

    /// The value in the grid's own form.
    fn value(&self) -> String {
        let (y, mo, d) = self.date;
        format!("{y:04}-{mo:02}-{d:02} {:02}:{:02}:{:02}{}", self.h, self.mi, self.s, self.tail)
    }
}

/// A date, a time of day, and what follows the seconds.
type Parts = ((i32, u32, u32), (u32, u32, u32), String);

/// `2026-11-20 14:05:09[.fff][ zone]`: the date, the time and what follows the seconds.
fn parse(v: &str) -> Option<Parts> {
    let (date, rest) = v.split_once(' ').unwrap_or((v, "00:00:00"));
    let mut d = date.split('-');
    let (y, mo, da) = (d.next()?.parse().ok()?, d.next()?.parse().ok()?, d.next()?.parse().ok()?);
    if d.next().is_some() || !(1..=12).contains(&mo) || da < 1 || da > days_in_month(y, mo) { return None; }
    let clock_len = rest.find(['.', ' ']).unwrap_or(rest.len());
    let (clock, tail) = rest.split_at(clock_len);
    let mut t = clock.split(':').map(|p| p.parse::<u32>().ok());
    let (h, mi, s) = (t.next()??, t.next()??, t.next()??);
    (h < 24 && mi < 60 && s < 60).then(|| ((y, mo, da), (h, mi, s), tail.to_string()))
}

fn is_leap(y: i32) -> bool { y % 4 == 0 && (y % 100 != 0 || y % 400 == 0) }

fn days_in_month(y: i32, m: u32) -> u32 {
    match m { 2 if is_leap(y) => 29, 2 => 28, 4 | 6 | 9 | 11 => 30, _ => 31 }
}

/// The day of the week, Monday 0 to Sunday 6.
fn weekday(y: i32, m: u32, d: u32) -> usize {
    // days since 1970-01-01 (a Thursday), after Howard Hinnant's days_from_civil
    let y = if m <= 2 { y - 1 } else { y } as i64;
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    (days + 3).rem_euclid(7) as usize
}

/// The date and time of day where the user is.
type Now = ((i32, u32, u32), (u32, u32, u32));

#[cfg(unix)]
fn now() -> Now {
    // SAFETY: localtime_r writes the broken-down time of `now` into `tm`, which lives on this stack
    unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&now, &mut tm).is_null() { return ((1970, 1, 1), (0, 0, 0)); }
        ((tm.tm_year + 1900, tm.tm_mon as u32 + 1, tm.tm_mday as u32), (tm.tm_hour as u32, tm.tm_min as u32, tm.tm_sec.min(59) as u32))
    }
}

#[cfg(windows)]
fn now() -> Now {
    // SAFETY: GetLocalTime only fills in the SYSTEMTIME it is given, which lives on this stack
    let t = unsafe {
        let mut t: windows_sys::Win32::Foundation::SYSTEMTIME = std::mem::zeroed();
        windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t);
        t
    };
    ((t.wYear as i32, t.wMonth as u32, t.wDay as u32), (t.wHour as u32, t.wMinute as u32, t.wSecond as u32))
}

#[cfg(target_arch = "wasm32")]
fn now() -> Now {
    let d = js_sys::Date::new_0();
    ((d.get_full_year() as i32, d.get_month() + 1, d.get_date()), (d.get_hours(), d.get_minutes(), d.get_seconds()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        assert_eq!(weekday(2026, 11, 26), 3); // a Thursday
        assert_eq!(weekday(2026, 11, 30), 0);
        assert_eq!(weekday(2000, 2, 29), 1);
        assert_eq!(weekday(1970, 1, 1), 3);
        assert_eq!(days_in_month(2024, 2), 29);
        assert_eq!(days_in_month(1900, 2), 28);
        assert_eq!(parse("2026-11-20 14:05:09.25 +02:00"), Some(((2026, 11, 20), (14, 5, 9), ".25 +02:00".into())));
        assert_eq!(parse("2026-02-30 00:00:00"), None);
        let mut c = Calendar::new(Some("2026-01-31 08:00:00"));
        c.step(-1);
        assert_eq!((c.year, c.month), (2025, 12));
        c.step(14);
        assert_eq!((c.year, c.month), (2027, 2));
        c.date = (2027, 2, 3);
        assert_eq!(c.value(), "2027-02-03 08:00:00");
        // Now: the month shown too; no fractions or time zone
        let mut c = Calendar::new(Some("2020-05-01 10:00:00.5 +02:00"));
        c.set_now(((2026, 12, 7), (14, 35, 9)));
        assert_eq!((c.value(), c.year, c.month), ("2026-12-07 14:35:09".to_string(), 2026, 12));
        let ((y, mo, d), (h, mi, s)) = now();
        assert!(y >= 2026 && (1..=12).contains(&mo) && (1..=31).contains(&d) && h < 24 && mi < 60 && s < 60);
    }
}
