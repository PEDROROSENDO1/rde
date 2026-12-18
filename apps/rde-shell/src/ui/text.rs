//! Formatação de data/hora e saudação para as views.

use chrono::{Datelike, Local, Timelike};

/// Hora local no formato `HH:MM` (ou `HH:MM:SS`).
pub fn time_text(show_seconds: bool) -> String {
    let now = Local::now();
    if show_seconds {
        now.format("%H:%M:%S").to_string()
    } else {
        now.format("%H:%M").to_string()
    }
}

/// Data curta em português: `sex, 11 dez`.
pub fn date_text() -> String {
    let now = Local::now();
    let weekday = match now.weekday() {
        chrono::Weekday::Mon => "seg",
        chrono::Weekday::Tue => "ter",
        chrono::Weekday::Wed => "qua",
        chrono::Weekday::Thu => "qui",
        chrono::Weekday::Fri => "sex",
        chrono::Weekday::Sat => "sáb",
        chrono::Weekday::Sun => "dom",
    };
    let month = match now.month() {
        1 => "jan",
        2 => "fev",
        3 => "mar",
        4 => "abr",
        5 => "mai",
        6 => "jun",
        7 => "jul",
        8 => "ago",
        9 => "set",
        10 => "out",
        11 => "nov",
        _ => "dez",
    };
    format!("{weekday}, {:02} {month}", now.day())
}

/// Saudação usada no desktop vazio.
pub fn greeting() -> &'static str {
    let hour = Local::now().hour();
    match hour {
        0..=5 => "Boa madrugada",
        6..=11 => "Bom dia",
        12..=17 => "Boa tarde",
        _ => "Boa noite",
    }
}
