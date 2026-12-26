use crate::i18n::{self, Language};
use chrono::{Datelike, Local, Weekday};

#[derive(Debug, Clone, Default)]
pub struct ClockState {
    pub time_str: String,
    pub seconds_str: String,
    pub date_en: String,
    pub date_de: String,
    pub weekday_key: &'static str,
}

impl ClockState {
    pub fn now() -> Self {
        let now = Local::now();
        let weekday_key = match now.weekday() {
            Weekday::Mon => "weekdays.mon",
            Weekday::Tue => "weekdays.tue",
            Weekday::Wed => "weekdays.wed",
            Weekday::Thu => "weekdays.thu",
            Weekday::Fri => "weekdays.fri",
            Weekday::Sat => "weekdays.sat",
            Weekday::Sun => "weekdays.sun",
        };
        Self {
            time_str: now.format("%H:%M").to_string(),
            seconds_str: now.format("%S").to_string(),
            date_en: now.format("%Y-%m-%d").to_string(),
            date_de: now.format("%d.%m.%Y").to_string(),
            weekday_key,
        }
    }

    pub fn date_line(&self, lang: Language) -> String {
        let day = if self.weekday_key.is_empty() {
            String::new()
        } else {
            i18n::t(lang, self.weekday_key)
        };
        let date = match lang {
            Language::En => &self.date_en,
            Language::De => &self.date_de,
        };
        if day.is_empty() {
            date.clone()
        } else {
            format!("{day}, {date}")
        }
    }
}
