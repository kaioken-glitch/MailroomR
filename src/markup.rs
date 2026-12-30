//! A small, safe subset of Markdown for chat: headings, bullets, quotes and **bold**.
//! Everything else, HTML included, is shown as the text it is.
use crate::theme::colors::muted;
use crate::ui::widgets::bold;
use crate::Message;
use iced::widget::{column, rich_text, row, space, span, text, text_editor};
use iced::{font, Element, Font};

#[derive(Debug, PartialEq)]
enum Line<'a> {
    Heading(&'a str),
    Bullet(&'a str),
    Quote(&'a str),
    Plain(&'a str),
}

fn classify(line: &str) -> Line<'_> {
    let start = line.trim_start();
    let heading = start.trim_start_matches('#');
    if (1..=6).contains(&(start.len() - heading.len())) && heading.starts_with(' ') {
        Line::Heading(heading.trim())
    } else if let Some(rest) = start.strip_prefix("- ").or_else(|| start.strip_prefix("* ")) {
        Line::Bullet(rest)
    } else if let Some(rest) = start.strip_prefix('>') {
        Line::Quote(rest.trim_start())
    } else {
        Line::Plain(line)
    }
}

/// Text split on paired `**`; the flag marks the bold parts. A lone `**` stays as typed.
fn runs(line: &str) -> Vec<(&str, bool)> {
    let mut out = Vec::new();
    let mut rest = line;
    while let Some((before, after)) = rest.split_once("**") {
        let Some((inside, tail)) = after.split_once("**") else { break };
        out.push((before, false));
        out.push((inside, true));
        rest = tail;
    }
    out.push((rest, false));
    out.retain(|(part, _)| !part.is_empty());
    out
}

fn styled<'a>(line: &'a str) -> Element<'a, Message> {
    let semibold = Font { weight: font::Weight::Semibold, ..Font::with_name("Inter") };
    let spans: Vec<text::Span<'a, ()>> =
        runs(line).into_iter().map(|(part, strong)| if strong { span(part).font(semibold) } else { span(part) }).collect();
    rich_text(spans).size(14).into()
}

/// What the line after a list item starts with, and how long the item's own marker is.
fn next_marker(line: &str) -> Option<(usize, String)> {
    for mark in ["- ", "* "] {
        if line.starts_with(mark) {
            return Some((mark.len(), mark.to_string()));
        }
    }
    let (number, _) = line.split_once(". ")?;
    if number.is_empty() || number.len() > 3 || !number.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((number.len() + 2, format!("{}. ", number.parse::<u16>().ok()? + 1)))
}

/// Applies a keystroke to a message being written. Enter carries a list on to the next line,
/// and Enter on an empty item ends the list.
pub fn type_into(content: &mut text_editor::Content, action: text_editor::Action) {
    use text_editor::{Action, Edit};
    let cursor = content.cursor();
    let list = match (&action, cursor.selection) {
        (Action::Edit(Edit::Enter), None) => content.line(cursor.position.line).and_then(|line| {
            let (length, marker) = next_marker(&line.text)?;
            (cursor.position.column >= length).then(|| (line.text.len() == length, length, marker))
        }),
        _ => None,
    };
    match list {
        Some((true, length, _)) => (0..length).for_each(|_| content.perform(Action::Edit(Edit::Backspace))),
        Some((false, _, marker)) => {
            content.perform(action);
            marker.chars().for_each(|c| content.perform(Action::Edit(Edit::Insert(c))));
        }
        None => content.perform(action),
    }
}

pub fn view(body: &str) -> Element<'_, Message> {
    let mut out = column![].spacing(2);
    // `lines` takes both \n and \r\n.
    for line in body.lines() {
        out = out.push(match classify(line) {
            Line::Heading(t) => bold(t).size(16).into(),
            Line::Bullet(t) => row![text("\u{2022}").size(14), styled(t)].spacing(8).into(),
            Line::Quote(t) => row![text("\u{2502}").size(14).color(muted()), styled(t)].spacing(8).into(),
            Line::Plain(t) if t.trim().is_empty() => space().height(8).into(),
            Line::Plain(t) => styled(t),
        });
    }
    out.into()
}

/// Plain lines that own their text, for the mail reader.
pub fn view_owned(body: String) -> Element<'static, Message> {
    let mut out = column![].spacing(2);
    for line in body.lines() {
        out = out.push(if line.trim().is_empty() {
            Element::from(space().height(8))
        } else {
            text(line.to_string()).size(14).wrapping(text::Wrapping::WordOrGlyph).into()
        });
    }
    out.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enter_continues_a_list_and_an_empty_item_ends_it() {
        use text_editor::{Action, Content, Edit, Motion};
        let mut c = Content::with_text("1. one");
        c.perform(Action::Move(Motion::DocumentEnd));
        type_into(&mut c, Action::Edit(Edit::Enter));
        assert_eq!(c.text().trim_end(), "1. one\n2.");
        type_into(&mut c, Action::Edit(Edit::Enter));
        assert_eq!(c.text().trim_end(), "1. one");
    }

    #[test]
    fn markdown_subset_keeps_lines_and_leaves_html_alone() {
        let lines: Vec<_> = "# Plan\r\n- one\n> said\n<b>x</b>".lines().map(classify).collect();
        assert_eq!(lines, [Line::Heading("Plan"), Line::Bullet("one"), Line::Quote("said"), Line::Plain("<b>x</b>")]);
        assert_eq!(runs("a **b** c **d"), [("a ", false), ("b", true), (" c **d", false)]);
    }
}
