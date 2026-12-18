//! Calendário aberto ao clicar no relógio da headerbar.
//!
//! O painel vive na superfície de overlay (como o menu de energia), porque a
//! superfície da barra tem a altura exata da headerbar e cortaria o popup.

use crate::ui::{Message, date_text};
use chrono::{Datelike, Local, NaiveDate};
use iced::widget::{Space, column, container, mouse_area, row};
use iced::{Alignment, Background, Border, Element, Length, Padding};
use rde_ui::prelude::*;

const PANEL_WIDTH: f32 = 306.0;
const CELL: f32 = 34.0;
const WEEKDAYS: [&str; 7] = ["Dom", "Seg", "Ter", "Qua", "Qui", "Sex", "Sáb"];
const MONTHS: [&str; 12] = [
    "janeiro",
    "fevereiro",
    "março",
    "abril",
    "maio",
    "junho",
    "julho",
    "agosto",
    "setembro",
    "outubro",
    "novembro",
    "dezembro",
];

pub fn view<'a>(
    theme: &'a RdeTheme,
    offset_months: i32,
    top_bar_height: f32,
    appear: f32,
) -> Element<'a, Message> {
    let appear = appear.clamp(0.0, 1.0);
    let today = Local::now().date_naive();
    let first = shift_months(month_start(today), offset_months);
    let title = month_title(first.year(), first.month0());

    let nav = row![
        icon_pill(
            theme,
            icons::chevron_left().clone(),
            Some("Mês anterior"),
            false,
            Message::CalendarPrev,
        ),
        Space::new().width(Length::Fill),
        strong(theme, title, 13.0, theme.text_primary()),
        Space::new().width(Length::Fill),
        icon_pill(
            theme,
            icons::chevron_right().clone(),
            Some("Próximo mês"),
            false,
            Message::CalendarNext,
        ),
    ]
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let mut grid = column![].spacing(2).width(Length::Fill);
    let leading = first.weekday().num_days_from_sunday() as usize;
    let days = days_in_month(first);

    let mut cells: Vec<Option<u32>> = Vec::with_capacity(42);
    cells.extend((0..leading).map(|_| None));
    cells.extend((1..=days).map(Some));
    while !cells.len().is_multiple_of(7) {
        cells.push(None);
    }

    let current_month = first.year() == today.year() && first.month() == today.month();
    for week in cells.chunks(7) {
        let mut line = row![].spacing(2).width(Length::Fill);
        for (weekday, day) in week.iter().enumerate() {
            let is_today = current_month && *day == Some(today.day());
            line = line.push(day_cell(theme, *day, weekday, is_today));
        }
        grid = grid.push(line);
    }

    let footer = row![
        text(theme, date_text(), 10.5, theme.text_muted()),
        Space::new().width(Length::Fill),
        text_button(
            theme,
            "Hoje",
            ButtonTone::Ghost,
            Some(Message::CalendarToday),
        ),
    ]
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let content = column![
        nav,
        Space::new().height(10),
        weekday_header(theme),
        Space::new().height(4),
        grid,
        Space::new().height(10),
        footer,
    ]
    .width(Length::Fill);

    let card = container(content)
        .width(Length::Fixed(PANEL_WIDTH))
        .padding(Padding::from([14.0, 14.0]))
        .style(move |_| style::popover(theme));

    // O cartão absorve o clique; clicar fora fecha o calendário.
    let card = mouse_area(card).on_press(Message::Noop);

    let layer = container(card)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::Center)
        .align_y(Alignment::Start)
        .padding(Padding {
            // Só o cartão anima; o fundo que fecha o calendário não se move.
            top: top_bar_height + 6.0 + (1.0 - appear) * 10.0,
            right: 0.0,
            bottom: 0.0,
            left: 0.0,
        });

    mouse_area(layer).on_press(Message::CloseOverlays).into()
}

fn weekday_header<'a>(theme: &'a RdeTheme) -> Element<'a, Message> {
    let mut header = row![].spacing(2).width(Length::Fill);
    for (index, name) in WEEKDAYS.iter().enumerate() {
        let color = if index == 0 || index == 6 {
            theme.text_muted()
        } else {
            theme.text_secondary()
        };
        header = header.push(
            container(text(theme, *name, 10.5, color))
                .width(Length::FillPortion(1))
                .align_x(Alignment::Center),
        );
    }
    header.into()
}

fn day_cell<'a>(
    theme: &'a RdeTheme,
    day: Option<u32>,
    weekday: usize,
    is_today: bool,
) -> Element<'a, Message> {
    let Some(day) = day else {
        return container(Space::new())
            .width(Length::FillPortion(1))
            .height(Length::Fixed(CELL))
            .into();
    };

    let color = if is_today {
        readable_on(theme.accent())
    } else if weekday == 0 || weekday == 6 {
        theme.text_muted()
    } else {
        theme.text_primary()
    };

    let number = container(text(theme, day.to_string(), 12.0, color))
        .width(Length::Fixed(CELL))
        .height(Length::Fixed(CELL))
        .center_x(Length::Fixed(CELL))
        .center_y(Length::Fixed(CELL))
        .style(move |_| {
            if is_today {
                container::Style {
                    background: Some(Background::Color(theme.accent())),
                    border: Border {
                        radius: (CELL / 2.0).into(),
                        ..Border::default()
                    },
                    text_color: Some(readable_on(theme.accent())),
                    ..container::Style::default()
                }
            } else {
                container::Style::default()
            }
        });

    container(number)
        .width(Length::FillPortion(1))
        .align_x(Alignment::Center)
        .into()
}

fn month_start(date: NaiveDate) -> NaiveDate {
    NaiveDate::from_ymd_opt(date.year(), date.month(), 1).unwrap_or(date)
}

fn shift_months(date: NaiveDate, delta: i32) -> NaiveDate {
    let total = date.year() * 12 + date.month0() as i32 + delta;
    let year = total.div_euclid(12);
    let month = total.rem_euclid(12) as u32 + 1;
    NaiveDate::from_ymd_opt(year, month, 1).unwrap_or(date)
}

fn days_in_month(date: NaiveDate) -> u32 {
    let next = shift_months(date, 1);
    next.signed_duration_since(date).num_days() as u32
}

fn month_title(year: i32, month0: u32) -> String {
    let name = MONTHS[month0 as usize];
    let mut chars = name.chars();
    let capitalized = match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    };
    format!("{capitalized} de {year}")
}

#[cfg(test)]
mod tests {
    use super::{days_in_month, month_start, month_title, shift_months};
    use chrono::NaiveDate;

    #[test]
    fn shifts_months_across_year_boundaries() {
        let december = NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
        assert_eq!(
            shift_months(december, 1),
            NaiveDate::from_ymd_opt(2027, 1, 1).unwrap()
        );
        let january = NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();
        assert_eq!(
            shift_months(january, -1),
            NaiveDate::from_ymd_opt(2025, 12, 1).unwrap()
        );
    }

    #[test]
    fn month_start_and_lengths_are_correct() {
        let date = NaiveDate::from_ymd_opt(2026, 12, 12).unwrap();
        let first = month_start(date);
        assert_eq!(first, NaiveDate::from_ymd_opt(2026, 12, 1).unwrap());
        assert_eq!(days_in_month(first), 31);
        assert_eq!(
            days_in_month(NaiveDate::from_ymd_opt(2026, 2, 1).unwrap()),
            28
        );
        assert_eq!(
            days_in_month(NaiveDate::from_ymd_opt(2024, 2, 1).unwrap()),
            29
        );
    }

    #[test]
    fn month_title_is_capitalized() {
        assert_eq!(month_title(2026, 11), "Dezembro de 2026");
    }
}
