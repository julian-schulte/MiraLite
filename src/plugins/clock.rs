use chrono::{Datelike, Local, Weekday};

#[derive(Debug, Clone, Default)]
pub struct ClockState {
    pub time_str: String,
    pub seconds_str: String,
    pub date_str: String,
    pub weekday_str: String,
}

impl ClockState {
    pub fn now() -> Self {
        let now = Local::now();
        let weekday_str = match now.weekday() {
            Weekday::Mon => "Montag",
            Weekday::Tue => "Dienstag",
            Weekday::Wed => "Mittwoch",
            Weekday::Thu => "Donnerstag",
            Weekday::Fri => "Freitag",
            Weekday::Sat => "Samstag",
            Weekday::Sun => "Sonntag",
        };
        Self {
            time_str: now.format("%H:%M").to_string(),
            seconds_str: now.format("%S").to_string(),
            date_str: now.format("%d.%m.%Y").to_string(),
            weekday_str: weekday_str.to_string(),
        }
    }
}
