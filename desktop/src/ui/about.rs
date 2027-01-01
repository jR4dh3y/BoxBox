//! The desktop build and installation, with the project links at the foot of About.

use gpui::{div, img, prelude::*, px, Context};

use super::TextScale;
use crate::components::{Button, ButtonSize, ButtonVariant};
use crate::format::full_date;
use crate::theme::*;
use crate::workspace::about::{version_label, ISSUES, LOGO_SIZE, REPOSITORY, SPONSOR};
use crate::workspace::{Load, Workspace};

fn value(text: impl Into<gpui::SharedString>) -> gpui::Div {
    div().text_13().text_color(c(TEXT_PRIMARY)).child(text.into())
}

fn link(id: &'static str, label: &'static str, glyph: &'static str, color: u32, url: &'static str) -> Button {
    Button::new(id).label(label).icon(glyph).icon_color(color).variant(ButtonVariant::Secondary).size(ButtonSize::Sm).on_click(move |_, _, cx| cx.open_url(url))
}

/// The page's column: wide enough for the longest fact, centred in the panel.
const COLUMN: f32 = 420.;

/// A fact: the label muted at the left, the value at the right.
fn fact(label: &'static str, text: impl Into<gpui::SharedString>, last: bool) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(16.))
        .px(px(14.))
        .py(px(9.))
        .when(!last, |row| row.border_b_1().border_color(c(BORDER_SECONDARY)))
        .child(div().flex_none().text_13().text_color(c(TEXT_SECONDARY)).child(label))
        .child(value(text).flex_1().min_w_0().text_right().truncate())
}

impl Workspace {
    pub(crate) fn render_about(&self, _: &mut Context<Self>) -> impl IntoElement {
        let (logo, installed, system) = match &self.about {
            Some(Load::Loaded(info)) => (
                info.logo.clone(),
                info.installed.map_or_else(|| "Unknown".to_string(), |millis| full_date(Some(millis))),
                info.system.clone().unwrap_or_else(|| "Linux".into()),
            ),
            _ => (None, "…".to_string(), "…".to_string()),
        };
        let header = div()
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .flex_none()
            .child(
                div()
                    .w_full()
                    .h(px(90.))
                    .rounded(px(10.))
                    .overflow_hidden()
                    .child(img("about-cover.png").size_full().rounded(px(10.)).object_fit(gpui::ObjectFit::Cover)),
            )
            .child(div().mt(px(-42.)).size(px(LOGO_SIZE)).when_some(logo, |slot, logo| slot.child(img(logo).size_full())))
            .child(div().text_size(px(22.)).font_weight(gpui::FontWeight::SEMIBOLD).text_color(c(TEXT_PRIMARY)).child("BoxBox"))
            .child(div().text_13().text_color(c(TEXT_SECONDARY)).child(format!("Desktop {}", version_label(env!("BOXBOX_VERSION")))));
        let facts = div()
            .flex_none()
            .w_full()
            .rounded(px(8.))
            .border_1()
            .border_color(c(BORDER_SECONDARY))
            .bg(c(SURFACE_PRIMARY))
            .overflow_hidden()
            .child(fact("Installed", installed, false))
            .child(fact("System", system, true));
        let project = div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(10.))
            .child(div().text_xs_tw().text_color(c(TEXT_SECONDARY)).text_center().child("Free and open source. A star or a sponsorship keeps it going."))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .justify_center()
                    .gap(px(8.))
                    .child(link("about-star", "Star on GitHub", "star", 0xf6cd65, REPOSITORY))
                    .child(link("about-sponsor", "Sponsor", "heart", 0xfc80b0, SPONSOR))
                    .child(link("about-issues", "Report an issue", "external-link", TEXT_SECONDARY, ISSUES)),
            );
        // The project's links sit at the foot of the page.
        div()
            .size_full()
            .min_h(px(398.))
            .flex()
            .justify_center()
            .py(px(12.))
            .child(div().w(px(COLUMN)).max_w_full().h_full().flex().flex_col().items_center().gap(px(16.)).child(header).child(facts).child(project.mt_auto()))
    }
}
