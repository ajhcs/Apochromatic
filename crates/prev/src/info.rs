//! What the inspectors show: facts about a file, readable sizes and
//! dates, and the labeled sections they are drawn in.

use std::path::Path;

use crate::{column, row};
use chrono::{DateTime, Local, NaiveDate, NaiveDateTime, TimeZone};
use iced::widget::{container, image, rule, text};
use iced::{Center, Element, Fill, Padding};

use crate::dialog::Format;

use crate::ui::{self, Type, component, style};

/// A labeled value in an inspector.
pub type Fact = (String, String);

/// Bytes as a short size, in the units file managers use.
pub fn human_size(bytes: u64) -> String {
    if bytes < 1000 {
        return crate::fl!("app-size-bytes", count = bytes);
    }
    let mut value = bytes as f64;
    let mut unit = 0;
    for next in 0..4 {
        value /= 1000.0;
        unit = next;
        if value < 1000.0 {
            break;
        }
    }
    let size = if value < 10.0 {
        format!("{value:.1}")
    } else {
        format!("{value:.0}")
    };
    match unit {
        0 => crate::fl!("app-size-kb", size = size),
        1 => crate::fl!("app-size-mb", size = size),
        2 => crate::fl!("app-size-gb", size = size),
        _ => crate::fl!("app-size-tb", size = size),
    }
}

fn readable<Tz: TimeZone>(time: &DateTime<Tz>) -> String
where
    Tz::Offset: std::fmt::Display,
{
    time.with_timezone(&Local)
        .format("%-d %B %Y, %H:%M")
        .to_string()
}

/// A PDF date, `D:YYYYMMDDHHmmSSOHH'mm'` with everything after the year
/// optional, as a readable local time. Other text is shown as it is.
pub fn pdf_date(raw: &str) -> String {
    let text = raw.trim().trim_start_matches("D:");
    let digits: String = text.chars().take_while(char::is_ascii_digit).collect();
    let part = |range: std::ops::Range<usize>, default: u32| {
        digits
            .get(range)
            .and_then(|part| part.parse().ok())
            .unwrap_or(default)
    };
    let Some(year) = digits.get(0..4).and_then(|year| year.parse::<i32>().ok()) else {
        return raw.to_owned();
    };
    let Some(date) = NaiveDate::from_ymd_opt(year, part(4..6, 1), part(6..8, 1)) else {
        return raw.to_owned();
    };
    let Some(naive) = date.and_hms_opt(part(8..10, 0), part(10..12, 0), part(12..14, 0)) else {
        return raw.to_owned();
    };
    // The zone: Z, or +HH'mm' / -HH'mm'; local time when absent.
    let zone = &text[digits.len()..];
    let offset = match zone.chars().next() {
        Some('Z') => Some(0),
        Some(sign @ ('+' | '-')) => {
            let numbers: String = zone[1..].chars().filter(char::is_ascii_digit).collect();
            let hours: i32 = numbers.get(0..2).and_then(|h| h.parse().ok()).unwrap_or(0);
            let minutes: i32 = numbers.get(2..4).and_then(|m| m.parse().ok()).unwrap_or(0);
            let seconds = hours * 3600 + minutes * 60;
            Some(if sign == '-' { -seconds } else { seconds })
        }
        _ => None,
    };
    let when = |naive: NaiveDateTime| match offset
        .and_then(chrono::FixedOffset::east_opt)
        .and_then(|zone| zone.from_local_datetime(&naive).single())
    {
        Some(time) => Some(readable(&time)),
        None => Local
            .from_local_datetime(&naive)
            .single()
            .map(|time| readable(&time)),
    };
    when(naive).unwrap_or_else(|| raw.to_owned())
}

const INSET: f32 = 20.;

/// The header stays put while the facts and any editing controls scroll together.
pub fn inspector<'a, Message: Clone + 'a>(
    title: String,
    on_close: Message,
    content: Element<'a, Message>,
    width: f32,
    on_resize: impl Fn(ui::resize::Drag) -> Message + 'a,
) -> Element<'a, Message> {
    let heading = container(ui::pane::heading(title, on_close))
        .padding(ui::dir::padding(14., 12., 12., INSET));
    let body = component::scroll(container(content).width(Fill).padding(Padding {
        top: 6.,
        bottom: 24.,
        left: INSET,
        right: INSET,
    }))
    .height(Fill);
    // The dock and resize target stay on the right in either reading direction.
    let panel = container(iced::widget::row![
        rule::vertical(1).style(ui::pane::divider),
        column![heading, body].width(Fill),
    ])
    .width(width)
    .height(Fill)
    .style(ui::pane::surface);
    ui::enter::from_right(ui::resize::on_left_edge(panel, on_resize))
}

/// Give the file an identity above its details. Keep size and page count
/// together so both are easy to see even with a long list of metadata.
pub fn file_view<'a, Message: 'a>(
    path: &Path,
    heading: String,
    width: f32,
    detail: Option<String>,
    mut extra: Vec<Fact>,
) -> Element<'a, Message> {
    let name = path
        .file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned();
    let format = match path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "pdf" => Some(Format::Pdf),
        "jpg" | "jpeg" => Some(Format::Jpeg),
        "png" => Some(Format::Png),
        "svg" | "svgz" => Some(Format::Svg),
        "txt" => Some(Format::Text),
        _ => None,
    };
    let icon: Element<'a, Message> = match format {
        Some(format) => image(ui::file_icons::icon(format))
            .width(38)
            .height(38)
            .into(),
        None => container(ui::icon::symbol(ui::Icon::Draft, 26.))
            .center(38)
            .into(),
    };
    let metadata = std::fs::metadata(path).ok();
    let subtitle = metadata
        .as_ref()
        .map(|m| human_size(m.len()))
        .into_iter()
        .chain(detail)
        .collect::<Vec<_>>()
        .join("  ·  ");
    let identity = column![ui::aligned(
        ui::styled(name, Type::TitleSmall)
            .font(Type::TitleSmall.font(true))
            .wrapping(text::Wrapping::WordOrGlyph)
    )]
    .push((!subtitle.is_empty()).then(|| {
        ui::aligned(
            ui::styled(subtitle, Type::BodyMedium)
                .size(13)
                .style(style::on_surface_variant),
        )
    }))
    .spacing(1)
    .width(Fill);
    let mut file = Vec::new();
    if let Some(folder) = path.parent() {
        file.push((
            crate::fl!("app-fact-folder"),
            prev_store::paths::abbreviate_home(folder)
                .to_string_lossy()
                .into_owned(),
        ));
    }
    if let Some(modified) = metadata.and_then(|m| m.modified().ok()) {
        file.push((
            crate::fl!("app-fact-modified"),
            readable(&DateTime::<Local>::from(modified)),
        ));
    }
    file.append(&mut extra);
    column![
        row![icon, identity].align_y(Center).spacing(12),
        section(heading, file, width)
    ]
    .spacing(8)
    .width(Fill)
    .into()
}

/// Section dividers follow the same rhythm as the Settings pane.
pub fn heading<'a, Message: 'a>(title: String) -> Element<'a, Message> {
    column![
        ui::pane::separator(),
        ui::aligned(ui::styled(title, Type::TitleSmall).font(Type::TitleSmall.font(true))),
    ]
    .padding(Padding {
        top: 8.,
        ..Padding::ZERO
    })
    .spacing(14)
    .into()
}

pub fn section<'a, Message: 'a>(
    title: String,
    facts: Vec<Fact>,
    width: f32,
) -> Element<'a, Message> {
    let mut rows = column![].spacing(10).width(Fill);
    let mut facts = facts
        .into_iter()
        .filter(|(_, value)| !value.trim().is_empty())
        .peekable();
    if facts.peek().is_some() {
        rows = rows.push(heading(title));
    }
    for (label, value) in facts {
        rows = rows.push(fact(label, value, width));
    }
    rows.into()
}

/// Allow descriptions, paths and translated labels to use the whole line
/// when they cannot fit side by side. Measure with the actual UI fonts.
fn fact<'a, Message: 'a>(label: String, value: String, width: f32) -> Element<'a, Message> {
    const GAP: f32 = 12.;
    let fits = !value.contains(['\r', '\n'])
        && value.len() < 512
        && ui::font::measure(&label, Type::BodyMedium)
            + ui::font::measure(&value, Type::BodyMedium)
            + GAP
            + 2. * INSET
            + 2.
            <= width;
    let label = ui::styled(label, Type::BodyMedium)
        .size(13)
        .wrapping(text::Wrapping::WordOrGlyph)
        .style(style::on_surface_variant);
    let value = ui::styled(value, Type::BodyMedium).wrapping(text::Wrapping::WordOrGlyph);
    if fits {
        row![ui::aligned(label), value]
            .spacing(GAP)
            .align_y(Center)
            .into()
    } else {
        column![ui::aligned(label), ui::aligned(value)]
            .spacing(1)
            .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_read_like_a_file_manager() {
        assert_eq!(human_size(512), "512 bytes");
        assert_eq!(human_size(1_500), "1.5 KB");
        assert_eq!(human_size(73_332), "73 KB");
        assert_eq!(human_size(25_965_009), "26 MB");
    }

    #[test]
    fn pdf_dates_become_readable() {
        let utc = pdf_date("D:20240315143000Z");
        let expected = readable(
            &chrono::Utc
                .with_ymd_and_hms(2024, 3, 15, 14, 30, 0)
                .unwrap(),
        );
        assert_eq!(utc, expected);
        let zoned = pdf_date("D:20240315143000+02'00'");
        let expected = readable(
            &chrono::Utc
                .with_ymd_and_hms(2024, 3, 15, 12, 30, 0)
                .unwrap(),
        );
        assert_eq!(zoned, expected);
        assert!(pdf_date("D:2024").contains("2024"));
        assert_eq!(pdf_date("sometime"), "sometime");
    }
}
