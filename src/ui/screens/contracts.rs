//! Contracts: the list, the document, and its details.
use crate::agreements::{when, Agreement, Form, Group, Modal, Msg, Party};
use crate::domain::person;
use crate::theme::colors::{self, muted, TEAL};
use crate::ui::widgets::*;
use crate::{App, Message};
use iced::widget::{button, center, checkbox, column, container, image, opaque, pick_list, responsive, row, scrollable, space, text, text_input};
use iced::{Center, Color, Element, Fill, Theme};

fn msg(m: Msg) -> Message {
    Message::Agreements(m)
}

/// Rounded-rectangle buttons: teal, or outlined in the given colour.
fn solid(_: &Theme, status: button::Status) -> button::Style {
    let a = if status == button::Status::Disabled { 0.45 } else if status == button::Status::Hovered { 0.85 } else { 1.0 };
    button::Style { background: Some(Color { a, ..TEAL }.into()), text_color: Color::WHITE, border: round(8.0, Color::TRANSPARENT), ..Default::default() }
}

fn outline(color: Color) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| button::Style {
        background: (status == button::Status::Hovered).then_some(colors::tint().into()),
        text_color: color,
        border: round(8.0, Color { a: 0.5, ..color }),
        ..Default::default()
    }
}

fn chip_style(on: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| button::Style {
        background: (on || status == button::Status::Hovered).then_some(colors::tint().into()),
        text_color: if on { TEAL } else { colors::ink() },
        border: round(99.0, if on { TEAL } else { colors::line() }),
        ..Default::default()
    }
}

fn wide<'a>(label: &'a str) -> iced::widget::Button<'a, Message> {
    button(bold(label).size(13).width(Fill).center()).width(Fill).padding([10, 12])
}

fn small<'a>(label: impl text::IntoFragment<'a>) -> text::Text<'a> {
    text(label).size(12).color(muted())
}

fn caps<'a>(label: impl text::IntoFragment<'a>) -> text::Text<'a> {
    bold(label).size(11).color(muted())
}

fn vline<'a>() -> Element<'a, Message> {
    container("").width(1).height(Fill).style(fill(colors::line())).into()
}

fn state_of(a: &Agreement) -> (&'static str, Color) {
    match a.group() {
        Group::Mine => ("Waiting for your signature", colors::amber()),
        Group::Waiting => ("Waiting on them", colors::amber()),
        Group::Completed => ("Completed", colors::green()),
        Group::Declined => ("Declined", colors::red()),
    }
}

fn pill<'a>(label: &'a str, color: Color) -> Element<'a, Message> {
    container(row![container("").width(6).height(6).style(move |_| container::Style {
        background: Some(color.into()), border: round(3.0, color), ..Default::default()
    }), text(label).size(11).color(color).wrapping(text::Wrapping::None)].spacing(6).align_y(Center))
    .padding([3, 9])
    .style(move |_| container::Style { background: Some(Color { a: 0.12, ..color }.into()), border: round(99.0, Color { a: 0.4, ..color }), ..Default::default() })
    .into()
}

fn name_of(p: &Party) -> String {
    if p.name.is_empty() { person(&p.email) } else { p.name.clone() }
}

fn entry<'a>(a: &'a Agreement, selected: bool) -> Element<'a, Message> {
    let mut lines = column![bold(a.name.as_str()).size(13), small(format!("{} \u{2022} {} page{}", a.id, a.pages, if a.pages == 1 { "" } else { "s" }))].spacing(4);
    lines = lines.push(match a.group() {
        Group::Mine => Element::from(column![small(format!("From: {} \u{2022} {}", name_of(&a.initiator), when(a.created))), pill("Pending action", colors::amber())].spacing(6)),
        Group::Waiting => small(format!("To: {}", a.cosigner.email)).into(),
        Group::Completed => row![icon(CHECK, colors::green()), small(format!("Completed \u{2022} {}", when(a.completed)))].spacing(4).align_y(Center).into(),
        Group::Declined => text("Declined").size(12).color(colors::red()).into(),
    });
    button(lines)
        .width(Fill)
        .padding(10)
        .style(move |_, status| button::Style {
            background: Some(if selected { colors::tint() } else if status == button::Status::Hovered { Color { a: 0.35, ..colors::tint() } } else { colors::surface() }.into()),
            text_color: colors::ink(),
            border: round(10.0, if selected { TEAL } else { colors::line() }),
            ..Default::default()
        })
        .on_press(msg(Msg::Select(a.id.clone())))
        .into()
}

fn list(app: &App) -> Element<'_, Message> {
    let s = &app.agreements;
    let count = |g| s.list.iter().filter(|a| a.group() == g).count();
    let chip = |label: String, g| button(text(label).size(12)).padding([5, 10]).style(chip_style(s.filter == Some(g))).on_press(msg(Msg::Filter(g)));
    let sort = button(row![icon(SORT, muted()), small(if s.oldest { "Oldest" } else { "Newest" })].spacing(4).align_y(Center))
        .padding([6, 8]).style(soft(false)).on_press(msg(Msg::Sort));
    let head = column![
        row![text_input("Search", &s.search).on_input(|v| msg(Msg::Search(v))).size(13).padding([6, 10]).style(field), sort].spacing(8).align_y(Center),
        row![
            chip(format!("Needs My Signature ({})", count(Group::Mine)), Group::Mine),
            chip(format!("Waiting ({})", count(Group::Waiting)), Group::Waiting)
        ].spacing(6),
    ]
    .spacing(8)
    .padding(12);

    let needle = s.search.trim().to_lowercase();
    let found = |a: &&Agreement| {
        needle.is_empty() || [&a.name, &a.id, &a.initiator.email, &a.cosigner.email].iter().any(|v| v.to_lowercase().contains(&needle))
    };
    let mut groups = column![].spacing(8).padding(iced::padding::all(12).top(8));
    for (g, title) in [(Group::Mine, "NEEDS MY SIGNATURE"), (Group::Waiting, "WAITING ON THEM"), (Group::Completed, "COMPLETED"), (Group::Declined, "DECLINED")] {
        if s.filter.is_some_and(|f| f != g) {
            continue;
        }
        let mut rows: Vec<_> = s.list.iter().filter(|a| a.group() == g).filter(found).collect();
        if s.oldest {
            rows.reverse();
        }
        if rows.is_empty() && g == Group::Declined {
            continue;
        }
        groups = groups.push(container(caps(format!("{title} ({})", rows.len()))).padding(iced::padding::top(8)));
        for a in rows {
            groups = groups.push(entry(a, s.selected.as_ref() == Some(&a.id)));
        }
    }
    if !s.note.is_empty() {
        groups = groups.push(text(s.note.as_str()).size(12).color(colors::red()));
    }
    let foot = column![
        wide("+ New contract").style(solid).on_press(msg(Msg::New)),
        wide("Verify Signed PDF").style(outline(colors::ink())).on_press(msg(Msg::Verify)),
    ]
    .spacing(8)
    .padding(12);
    column![head, divider(), scrollable(groups).height(Fill), divider(), foot].into()
}

fn document(app: &App) -> Element<'_, Message> {
    let s = &app.agreements;
    let Some(a) = s.current() else {
        return center(empty("No contract selected", "Upload a PDF with New contract, or pick one from the list.")).into();
    };
    let zoom = s.zoom + 100;
    let tool = |label: &'static str, m: Msg| button(text(label).size(13)).padding([3, 9]).style(outline(muted())).on_press(msg(m));
    let (label, color) = state_of(a);
    let head = column![
        row![bold(a.name.as_str()).size(16).width(Fill), pill(label, color)].spacing(12).align_y(Center),
        row![
            small(format!("Page {} of {}", s.page + 1, s.pages.len().max(1))),
            tool("\u{2212}", Msg::Zoom(-25)),
            small(format!("{zoom}%")),
            tool("+", Msg::Zoom(25)),
            tool(if s.full { "Exit fullscreen" } else { "Fullscreen" }, Msg::Full),
        ]
        .spacing(8)
        .align_y(Center),
    ]
    .spacing(8)
    .padding([10, 16]);

    let body: Element<'_, Message> = if s.pages.is_empty() {
        center(small(s.preview_note.as_str())).into()
    } else {
        responsive(move |size| {
            // 100% fits the column, up to a comfortable reading width.
            let width = (size.width - 40.0).clamp(200.0, 760.0) * f32::from(zoom) / 100.0;
            let mut sheets = column![].spacing(12).padding([16, 20]).align_x(Center);
            for p in &s.pages {
                let height = width * p.height as f32 / p.width as f32;
                sheets = sheets.push(image(p.handle.clone()).width(width).height(height));
            }
            let sheets = container(sheets).center_x((width + 40.0).max(size.width));
            scrollable(sheets)
                .direction(scrollable::Direction::Both { vertical: Default::default(), horizontal: Default::default() })
                .on_scroll(|v| {
                    let seen = (v.absolute_offset().y + v.bounds().height / 2.0) / v.content_bounds().height.max(1.0);
                    msg(Msg::Scrolled(seen))
                })
                .width(Fill)
                .height(Fill)
                .into()
        })
        .into()
    };
    column![head, divider(), container(body).width(Fill).height(Fill).style(fill(colors::side()))].into()
}

fn party<'a>(heading: &'a str, p: &'a Party, mine: bool) -> Element<'a, Message> {
    let signed = p.signed_at > 0;
    let badge = if signed { pill("Signed", colors::green()) } else { pill("Pending", colors::amber()) };
    let mut card = column![
        row![small(heading), space::horizontal(), badge].align_y(Center),
        bold(format!("{} \u{2022} {}", name_of(p), p.role)).size(13),
        small(p.email.as_str()),
    ]
    .spacing(4);
    card = if signed {
        card.push(small(format!("Title: {}", p.title)))
            .push(small(format!("Signed: {}", when(p.signed_at))))
            .push(small("Verification: Google account confirmed"))
    } else {
        card.push(small(if mine { "Pending your signature" } else { "Pending their signature" }))
    };
    container(card).padding(12).width(Fill).style(boxed(colors::surface(), 10.0)).into()
}

fn details(app: &App) -> Element<'_, Message> {
    let Some(a) = app.agreements.current() else { return space().into() };
    let mut trail = column![].spacing(10);
    for (at, actor, action) in &a.audit {
        let who = if actor == "Mailroom" { actor.clone() } else { person(actor) };
        let dot = container("").width(7).height(7).style(move |_| container::Style {
            background: Some(muted().into()), border: round(4.0, muted()), ..Default::default()
        });
        let what = match action.as_str() {
            "created" => "Document created".into(),
            "signed" => "Signed".into(),
            "sent" => "Sent for signature".into(),
            "viewed" => "Opened and viewed".into(),
            "sealed" => "Sealed with certificate".into(),
            "downloaded" => "Downloaded".into(),
            other => other.replacen("declined", "Declined", 1),
        };
        trail = trail.push(row![container(dot).padding(iced::padding::top(5)), column![text(format!("{what} by {who}")).size(12), small(when(*at))].spacing(2)].spacing(10));
    }
    if a.status == "pending" {
        trail = trail.push(small("Pending: awaiting co-signer signature"));
    }
    let mine = a.group() == Group::Mine;
    let body = column![
        caps("CONTRACT DETAILS"),
        text(format!("Contract ID: {}", a.id)).size(13),
        small(format!("Created: {}", when(a.created))),
        divider(),
        caps("PARTIES"),
        party("SIGNER (Initiator)", &a.initiator, false),
        party("CO-SIGNER (Recipient)", &a.cosigner, mine),
        divider(),
        caps("AUDIT TRAIL"),
        trail,
    ]
    .spacing(10)
    .padding(16);

    let download = || wide("Download PDF").style(solid).on_press(Message::Download(a.id.clone()));
    let actions: Element<'_, Message> = match a.group() {
        Group::Mine => row![
            wide("Decline").style(outline(colors::red())).on_press(msg(Msg::Decline)),
            wide("Sign Now \u{2192}").style(solid).on_press(msg(Msg::Sign)),
        ]
        .spacing(10)
        .into(),
        Group::Waiting => small(format!("Waiting for {} to sign.", name_of(&a.cosigner))).into(),
        Group::Completed => download().into(),
        Group::Declined => text(format!("Declined: {}", a.reason)).size(12).color(colors::red()).into(),
    };
    let mut foot = column![actions].spacing(8).padding(16);
    if !app.saved_note.is_empty() {
        foot = foot.push(small(app.saved_note.as_str()));
    }
    foot = foot.push(
        text("Recorded in Mailroom, not a licensed advanced e-signature. A Certificate of Completion is added once both sign.")
            .size(11).color(muted()).width(Fill).center(),
    );
    column![scrollable(body).height(Fill), divider(), foot].into()
}

pub fn view(app: &App) -> Element<'_, Message> {
    if app.agreements.full {
        return framed(document(app));
    }
    framed(row![
        container(list(app)).width(280).height(Fill),
        vline(),
        container(document(app)).width(Fill).height(Fill),
        vline(),
        container(details(app)).width(310).height(Fill),
    ])
}

fn signing_fields<'a>(f: &'a Form) -> iced::widget::Column<'a, Message> {
    let input = |hint, value: &'a str, on: fn(String) -> Msg| text_input(hint, value).on_input(move |v| msg(on(v))).padding([8, 10]).style(field);
    column![
        input("Your full name", &f.full_name, Msg::FullName),
        input("Your role or title, e.g. Director", &f.title, Msg::Title),
        checkbox(f.consent).label("I have read this document and agree to sign it under my name").text_size(13).on_toggle(|v| msg(Msg::Consent(v))),
        small("Next, your browser opens Google so you can confirm your account."),
    ]
    .spacing(10)
}

/// The open window over the whole app, if any.
pub fn modal(app: &App) -> Option<Element<'_, Message>> {
    let s = &app.agreements;
    let close = |label: &'static str| wide(label).style(outline(colors::ink())).on_press(msg(Msg::Close));
    let actions = |f: &Form, label: &'static str| {
        let go = if f.sending { "Signing..." } else if f.busy { "Finish in your browser..." } else { label };
        let cancel = close("Cancel").on_press_maybe((!f.sending).then(|| msg(Msg::Close)));
        row![cancel, wide(go).style(solid).on_press_maybe((!f.busy).then(|| msg(Msg::Submit)))].spacing(10)
    };
    let note = |n: &str| text(n.to_string()).size(12).color(colors::red());
    let card = match s.modal.as_ref()? {
        Modal::New(f) => {
            let chosen = f.file.as_ref().map_or("No file chosen", |(n, _)| n.as_str());
            let pick = button(text("Choose PDF").size(13)).padding([8, 12]).style(outline(colors::ink())).on_press_maybe((!f.busy).then(|| msg(Msg::PickPdf)));
            column![
                bold("New contract").size(18),
                row![pick, small(chosen)].spacing(10).align_y(Center),
                pick_list(s.members.clone(), f.to.clone(), |v| msg(Msg::To(v))).placeholder("Who signs with you?").width(Fill).padding([8, 10]),
                signing_fields(f),
                note(&f.note),
                actions(f, "Sign and send"),
            ]
        }
        Modal::Sign(id, f) => {
            let name = s.list.iter().find(|a| &a.id == id).map_or("", |a| a.name.as_str());
            column![bold("Sign contract").size(18), small(format!("{name} \u{2022} {id}")), signing_fields(f), note(&f.note), actions(f, "Sign with Google")]
        }
        Modal::Decline(id, reason, problem) => column![
            bold("Decline contract").size(18),
            small(format!("{id}. The sender is told why.")),
            text_input("Reason (required)", reason).on_input(|v| msg(Msg::Reason(v))).on_submit(msg(Msg::Submit)).padding([8, 10]).style(field),
            note(problem),
            row![close("Cancel"), wide("Decline").style(outline(colors::red())).on_press(msg(Msg::Submit))].spacing(10),
        ],
        Modal::Verified(title, detail, sha) => column![
            bold(title.as_str()).size(18),
            text(detail.as_str()).size(13),
            small(if sha.is_empty() { String::new() } else { format!("SHA-256: {sha}") }).wrapping(text::Wrapping::Glyph),
            close("Close"),
        ],
    };
    let card = container(card.spacing(12)).padding(24).width(460).style(boxed(colors::bg(), 14.0));
    let shade = center(opaque(card)).style(fill(Color { a: 0.6, ..Color::BLACK }));
    Some(opaque(shade))
}
