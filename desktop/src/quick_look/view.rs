//! How the Quick Look window looks: a header with the file's name and facts,
//! the preview, and a bar of controls for pages and playback.

use std::time::Duration;

use gpui::{
    canvas, div, img, list, prelude::*, px, relative, Action, AnyElement, App, Context, Div, FontWeight, MouseButton, MouseDownEvent, MouseMoveEvent,
    ObjectFit, Render, SharedString, Window,
};

use super::player::{clock, Playback};
use super::{Close, Content, MediaView, Next, NextPage, OpenInApp, PdfView, Previous, PreviousPage, QuickLook, LOADING_DELAY, WINDOW_SIZE};
use crate::components::{emblemed, Button, ButtonSize, ButtonVariant, Ellipsis, EntryIcon, Type};
use crate::format::{file_size, type_description};
use crate::theme::*;
use crate::ui::thin_icon;
use crate::workspace::quick_look::QUICK_LOOK_ICON;

const PADDING: f32 = 16.;

impl Render for QuickLook {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // GPUI names the window only after its first commit, so a tiling
        // compositor sizes it before it knows it; a floating one keeps this.
        if !std::mem::replace(&mut self.sized, true) {
            cx.on_next_frame(window, |_, window, _| window.resize(gpui::size(px(WINDOW_SIZE.0), px(WINDOW_SIZE.1))));
        }
        if window.focused(cx).is_none() {
            self.focus.focus(window);
        }
        if self.titled != self.subject.item.name {
            self.titled = self.subject.item.name.clone();
            window.set_window_title(&self.titled);
        }
        self.page_width = ((f32::from(window.viewport_size().width) - PADDING * 2.) * window.scale_factor()).max(1.) as u32;
        self.icon_waiting.set(false);
        let body = self.body(cx);
        let footer = self.footer(cx);
        div()
            .id("quick-look")
            .key_context("QuickLook")
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::close))
            .on_action(cx.listener(Self::open_in_app))
            .on_action(cx.listener(|this, _: &Previous, _, cx| this.step(-1, cx)))
            .on_action(cx.listener(|this, _: &Next, _, cx| this.step(1, cx)))
            .on_action(cx.listener(|this, _: &PreviousPage, _, cx| this.turn_page(-1, cx)))
            .on_action(cx.listener(|this, _: &NextPage, _, cx| this.turn_page(1, cx)))
            .size_full()
            .flex()
            .flex_col()
            .bg(c(SURFACE_PRIMARY))
            .text_color(c(TEXT_PRIMARY))
            .font_family(self.style.sans.clone())
            .type_13()
            .child(self.header())
            .child(div().flex_1().min_h_0().overflow_hidden().child(body))
            .children(footer)
    }
}

impl QuickLook {
    fn header(&self) -> Div {
        let item = &self.subject.item;
        let mut facts: Vec<String> = vec![if item.is_dir { "Folder".into() } else { type_description(&item.name).into_owned() }];
        if !item.is_dir {
            facts.push(file_size(item.size));
        }
        match &self.content {
            Content::Picture { width, height, .. } => facts.push(format!("{width} × {height}")),
            Content::Text { lines, .. } => facts.push(counted(lines.len(), "line")),
            Content::Pdf(pdf) => facts.push(counted(pdf.count, "page")),
            Content::Media(media) => facts.extend(media.status.duration.map(clock)),
            Content::Loading | Content::Folder | Content::Other { .. } => {}
        }
        div()
            .flex_none()
            .h(px(52.))
            .px(px(PADDING))
            .flex()
            .items_center()
            .gap(px(12.))
            .border_b_1()
            .border_color(c(BORDER_SECONDARY))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(div().font_weight(FontWeight::MEDIUM).ellipsis().child(item.name.clone()))
                    .child(div().type_xs().text_color(c(TEXT_MUTED)).ellipsis().child(facts.join(" · "))),
            )
            .child(
                Button::new("quick-look-open")
                    .label(if item.is_dir { "Open" } else { "Open in App" })
                    .icon("external-link")
                    .variant(ButtonVariant::Secondary)
                    .size(ButtonSize::Sm)
                    .on_click(|_, window, cx| window.dispatch_action(OpenInApp.boxed_clone(), cx)),
            )
            .child(
                Button::new("quick-look-close")
                    .icon("x")
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::Icon)
                    .on_click(|_, window, cx| window.dispatch_action(Close.boxed_clone(), cx)),
            )
    }

    fn body(&self, cx: &mut Context<Self>) -> AnyElement {
        match &self.content {
            Content::Loading => {
                let late = self.shown_at.elapsed() >= LOADING_DELAY;
                centered().text_color(c(TEXT_MUTED)).when(late, |body| body.child("Loading…")).into_any_element()
            }
            // An id gives the image the state GPUI keeps an animation's frame in.
            Content::Picture { image, .. } => {
                centered().p(px(PADDING)).child(img(image.clone()).id(("quick-look-picture", self.generation as usize)).size_full().object_fit(ObjectFit::ScaleDown)).into_any_element()
            }
            Content::Text { lines, list: state, .. } => {
                let lines = lines.clone();
                let gutter = lines.len().to_string().len() as f32 * 8. + 16.;
                div()
                    .size_full()
                    .py(px(8.))
                    .font_family(self.style.mono.clone())
                    .text_size(px(13.))
                    .line_height(px(20.))
                    .child(
                        list(state.clone(), move |index, _, _| {
                            let line = lines[index].clone();
                            div()
                                .flex()
                                .px(px(PADDING))
                                .child(div().flex_none().w(px(gutter)).text_color(c(TEXT_DISABLED)).child(SharedString::from((index + 1).to_string())))
                                .child(div().flex_1().min_w_0().child(if line.is_empty() { SharedString::from(" ") } else { line }))
                                .into_any_element()
                        })
                        .size_full(),
                    )
                    .into_any_element()
            }
            Content::Pdf(pdf) => self.page(pdf, cx).into_any_element(),
            Content::Media(media) => self.media(media, cx).into_any_element(),
            Content::Folder => self.no_preview(None, None, cx).into_any_element(),
            Content::Other { poster, note } => self.no_preview(poster.clone(), note.clone(), cx).into_any_element(),
        }
    }

    fn page(&self, pdf: &PdfView, cx: &mut Context<Self>) -> Div {
        centered()
            .relative()
            .bg(c(SURFACE_SECONDARY))
            .p(px(PADDING))
            .on_scroll_wheel(cx.listener(|this, event: &gpui::ScrollWheelEvent, _, cx| this.scroll_pages(event, cx)))
            .children(pdf.image.clone().map(|image| img(image).size_full().object_fit(ObjectFit::Contain)))
            .children(pdf.error.clone().map(|error| div().absolute().bottom(px(PADDING)).text_color(c(DANGER)).child(error)))
    }

    fn media(&self, media: &MediaView, cx: &mut Context<Self>) -> Div {
        let frame = media.frame.clone();
        let failed = match &media.status.playback {
            Playback::Failed(reason) => Some(reason.clone()),
            _ => None,
        };
        let stage = centered().relative().bg(gpui::black()).cursor_pointer().on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, _, cx| this.toggle_playing(cx)));
        match (frame, failed) {
            (_, Some(reason)) => stage.text_color(c(TEXT_SECONDARY)).child(div().max_w(px(480.)).text_center().child(reason)),
            (Some(frame), None) => stage.child(img(frame).size_full().object_fit(ObjectFit::Contain)),
            // Audio, or a video before its first frame: the cover, waveform or icon.
            (None, None) => match media.poster.clone() {
                Some(poster) => stage.p(px(PADDING * 2.)).child(img(poster).size_full().object_fit(ObjectFit::ScaleDown)),
                None => stage.child(self.icon(cx)),
            },
        }
    }

    fn no_preview(&self, poster: Option<std::sync::Arc<gpui::RenderImage>>, note: Option<String>, cx: &mut Context<Self>) -> Div {
        let note = match (&poster, note) {
            (_, Some(note)) => Some(note),
            (None, None) if !self.subject.item.is_dir => Some("There is no preview for this kind of file.".to_string()),
            _ => None,
        };
        let picture = match poster {
            Some(poster) => div().flex_1().min_h_0().w_full().flex().items_center().justify_center().child(img(poster).size_full().object_fit(ObjectFit::ScaleDown)),
            None => div().child(self.icon(cx)),
        };
        centered()
            .flex_col()
            .gap(px(12.))
            .p(px(PADDING * 2.))
            .child(picture)
            .children(note.map(|note| div().max_w(px(520.)).text_center().text_color(c(TEXT_MUTED)).child(note)))
    }

    /// The file's icon, as the folder shows it.
    fn icon(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(workspace) = self.workspace.upgrade() else { return div().into_any_element() };
        let workspace = workspace.read(cx);
        let (api, item) = (&self.subject.api, &self.subject.item);
        match workspace.item_icon(api, item, QUICK_LOOK_ICON) {
            EntryIcon::Theme(image) => img(image).size(px(QUICK_LOOK_ICON)).into_any_element(),
            EntryIcon::Waiting => {
                // `follow` draws again once the workspace has it.
                self.icon_waiting.set(true);
                div().size(px(QUICK_LOOK_ICON)).into_any_element()
            }
            EntryIcon::Glyph => {
                let style = workspace.glyph_style(api, item);
                let tone = c(style.tint.unwrap_or(if item.is_dir { FOLDER } else { TEXT_SECONDARY }));
                emblemed(thin_icon(style.glyph, QUICK_LOOK_ICON, tone), style.emblem, QUICK_LOOK_ICON, tone).into_any_element()
            }
        }
    }

    fn footer(&self, cx: &mut Context<Self>) -> Option<Div> {
        let bar = div().flex_none().h(px(44.)).px(px(12.)).flex().items_center().gap(px(8.)).border_t_1().border_color(c(BORDER_SECONDARY));
        match &self.content {
            Content::Pdf(pdf) => Some(
                bar.justify_center()
                    .child(
                        Button::new("quick-look-previous-page")
                            .icon("chevron-left")
                            .variant(ButtonVariant::Ghost)
                            .size(ButtonSize::Icon)
                            .disabled(pdf.page == 0)
                            .on_click(|_, window, cx| window.dispatch_action(PreviousPage.boxed_clone(), cx)),
                    )
                    .child(div().min_w(px(120.)).text_center().text_color(c(TEXT_SECONDARY)).child(format!("Page {} of {}", pdf.page + 1, pdf.count)))
                    .child(
                        Button::new("quick-look-next-page")
                            .icon("chevron-right")
                            .variant(ButtonVariant::Ghost)
                            .size(ButtonSize::Icon)
                            .disabled(pdf.page + 1 >= pdf.count)
                            .on_click(|_, window, cx| window.dispatch_action(NextPage.boxed_clone(), cx)),
                    ),
            ),
            Content::Media(media) if !matches!(media.status.playback, Playback::Failed(_)) => Some(self.controls(media, bar, cx)),
            Content::Text { truncated: true, .. } => Some(bar.type_xs().text_color(c(TEXT_MUTED)).child("Showing the start of the file. Open it to see the rest.")),
            _ => None,
        }
    }

    fn controls(&self, media: &MediaView, bar: Div, cx: &mut Context<Self>) -> Div {
        let status = &media.status;
        let playing = status.playback == Playback::Playing;
        let share = match status.duration {
            Some(duration) if !duration.is_zero() => (status.position.as_secs_f32() / duration.as_secs_f32()).clamp(0., 1.),
            _ => 0.,
        };
        let this = cx.entity().downgrade();
        let muting = this.clone();
        let bounds = self.seek_bar.clone();
        let seek = div()
            .id("quick-look-seek")
            .relative()
            .flex_1()
            .h(px(20.))
            .flex()
            .items_center()
            .cursor_pointer()
            .child(canvas(move |area, _, _| bounds.set(area), |_, _, _, _| {}).absolute().inset_0())
            .child(div().w_full().h(px(4.)).rounded_full().bg(alpha(TEXT_MUTED, 0.35)).child(div().h_full().w(relative(share)).rounded_full().bg(c(self.style.accent))))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, event: &MouseDownEvent, _, cx| this.seek_at(event.position.x, cx)))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                if event.pressed_button == Some(MouseButton::Left) {
                    this.seek_at(event.position.x, cx);
                }
            }));
        bar.child(
            Button::new("quick-look-play")
                .icon(if playing { "pause" } else { "play" })
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::Icon)
                .on_click(move |_, _, cx: &mut App| {
                    this.update(cx, |this, cx| this.toggle_playing(cx)).ok();
                }),
        )
        .child(time(status.position))
        .child(seek)
        .child(time(status.duration.unwrap_or_default()))
        .child(
            Button::new("quick-look-mute")
                .icon(if status.muted { "volume-x" } else { "volume-2" })
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::Icon)
                .on_click(move |_, _, cx: &mut App| {
                    muting.update(cx, |this, cx| this.toggle_muted(cx)).ok();
                }),
        )
    }
}

fn centered() -> Div {
    div().size_full().flex().items_center().justify_center().overflow_hidden()
}

fn time(at: Duration) -> Div {
    div().flex_none().min_w(px(44.)).text_center().type_xs().text_color(c(TEXT_SECONDARY)).child(clock(at))
}

fn counted(count: usize, noun: &str) -> String {
    if count == 1 {
        format!("1 {noun}")
    } else {
        format!("{count} {noun}s")
    }
}
