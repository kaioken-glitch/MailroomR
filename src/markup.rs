//! A small, safe subset of Markdown for chat: headings, bullets, quotes and **bold**.
//! Everything else, HTML included, is shown as the text it is.
use crate::theme::colors::muted;
use crate::ui::widgets::bold;
use crate::Message;
use iced::widget::{column, rich_text, row, space, span, text};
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_subset_keeps_lines_and_leaves_html_alone() {
        let lines: Vec<_> = "# Plan\r\n- one\n> said\n<b>x</b>".lines().map(classify).collect();
        assert_eq!(lines, [Line::Heading("Plan"), Line::Bullet("one"), Line::Quote("said"), Line::Plain("<b>x</b>")]);
        assert_eq!(runs("a **b** c **d"), [("a ", false), ("b", true), (" c **d", false)]);
    }
}
