//! `lib/components/ui/Modal.svelte`: backdrop, panel, title bar, body and footer.

use gpui::{div, prelude::*, px, rgba, Animation, AnimationExt as _, AnyElement, App, ClickEvent, FontWeight, Window};

use super::{motion, Tooltip, Type, ROUNDED, ROUNDED_LG};
use crate::theme::*;
use crate::ui::icon;

type CloseHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

#[derive(Clone, Copy)]
pub enum ModalSize {
    /// A short question and its answers.
    Sm,
    /// `max-w-md`
    Md,
    /// `max-w-3xl`
    Lg,
    /// `max-w-2xl`
    Xl,
    Settings,
}

enum Title {
    Standard(AnyElement),
    Settings(AnyElement),
}

#[derive(IntoElement)]
pub struct Modal {
    title: Option<Title>,
    /// Drawn before the title, such as the icon of the item a dialog is about.
    leading: Option<AnyElement>,
    size: ModalSize,
    padded: bool,
    /// The footer sits on the body without a dividing line.
    seamless: bool,
    body: Vec<AnyElement>,
    footer: Vec<AnyElement>,
    on_close: Option<CloseHandler>,
    close_selector: Option<&'static str>,
    show_close: bool,
}

impl Modal {
    pub fn new() -> Self {
        Self { title: None, leading: None, size: ModalSize::Md, padded: true, seamless: false, body: Vec::new(), footer: Vec::new(), on_close: None, close_selector: None, show_close: true }
    }

    /// Text, or an element such as selectable text.
    pub fn title(mut self, title: impl IntoElement) -> Self {
        self.title = Some(Title::Standard(title.into_any_element()));
        self
    }

    /// The larger, borderless header used by Settings panes.
    pub fn settings_title(mut self, title: impl IntoElement) -> Self {
        self.title = Some(Title::Settings(title.into_any_element()));
        self
    }

    pub fn leading(mut self, element: impl IntoElement) -> Self {
        self.leading = Some(element.into_any_element());
        self
    }

    pub fn size(mut self, size: ModalSize) -> Self {
        self.size = size;
        self
    }

    /// Content that manages its own spacing, like a two-pane layout, sets this false.
    pub fn padded(mut self, padded: bool) -> Self {
        self.padded = padded;
        self
    }

    pub fn seamless(mut self) -> Self {
        self.seamless = true;
        self
    }

    pub fn body(mut self, element: impl IntoElement) -> Self {
        self.body.push(element.into_any_element());
        self
    }

    pub fn footer(mut self, element: impl IntoElement) -> Self {
        self.footer.push(element.into_any_element());
        self
    }

    /// A test selector for the close button.
    pub fn close_selector(mut self, selector: &'static str) -> Self {
        self.close_selector = Some(selector);
        self
    }

    pub fn on_close(mut self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_close = Some(Box::new(handler));
        self
    }

    /// Omits the top-right × button when the footer already provides an explicit Cancel or Close action.
    pub fn without_close_button(mut self) -> Self {
        self.show_close = false;
        self
    }
}

impl RenderOnce for Modal {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let max_width: f32 = match self.size {
            ModalSize::Sm => 340.,
            ModalSize::Md => 448.,
            ModalSize::Xl => 672.,
            ModalSize::Settings => 960.,
            ModalSize::Lg => 768.,
        };
        let width = max_width.min(f32::from(window.viewport_size().width) - 32.).max(0.);
        // max-h-[90vh] with the mx-4 margin: a short window scrolls the body, so the
        // title bar and the footer's buttons stay in it.
        let max_height = (f32::from(window.viewport_size().height) - 32.).max(0.);
        let settings = matches!(self.title, Some(Title::Settings(_))) || matches!(self.size, ModalSize::Settings);
        let close_radius = if settings { ROUNDED_LG } else { ROUNDED };
        let close = div()
            .id("modal-close")
            .flex()
            .items_center()
            .justify_center()
            .size(px(if settings { 32. } else { 28. }))
            .rounded(px(close_radius))
            .when(settings, |button| button.tooltip(Tooltip::text("Close")))
            .text_color(c(TEXT_SECONDARY))
            .cursor_pointer()
            .hover(|style| style.text_color(c(TEXT_PRIMARY)))
            .child(icon("x", 16., c(TEXT_SECONDARY)))
            .when_some(self.close_selector, |el, selector| el.debug_selector(move || selector.to_string()))
            .when_some(self.on_close, |el, handler| el.on_click(handler));
        let mut close = self.show_close.then(|| motion::interact("modal-close-feedback", close).fill(c(SURFACE_ELEVATED)).rounded(close_radius));
        // fixed inset-0 flex items-center justify-center bg-black/55
        let backdrop = div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x0000008c))
            // What is behind the dialog takes no hover or clicks while it is open.
            .occlude();
        // The shade darkens in as the panel fades in.
        let backdrop = match motion::enabled(cx) {
            true => backdrop
                .with_animation("modal-backdrop", Animation::new(motion::DIALOG).with_easing(motion::ease_out), |backdrop, t| {
                    backdrop.bg(gpui::Rgba { r: 0., g: 0., b: 0., a: 0.55 * t })
                })
                .into_any_element(),
            false => backdrop.into_any_element(),
        };
        let titled = self.title.is_some();
        let bottom = if self.seamless && !self.footer.is_empty() { 6. } else { 16. };
        let panel =
                // mx-4 max-h-[90vh] w-full max-w-* flex-col overflow-hidden rounded-lg border
                // border-border-primary bg-surface-secondary shadow-2xl
                // A definite width, not w-full capped by max-w: a percentage leaves wrapped
                // text measured as one line, and the footer would fall outside the panel.
                div()
                    .debug_selector(|| "modal-panel".into())
                    .mx(px(16.))
                    .w(px(width))
                    .max_h(px(max_height))
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .rounded(px(if settings { 20. } else { ROUNDED_LG }))
                    .border_1()
                    .border_color(c(BORDER_PRIMARY))
                    .bg(c(SURFACE_SECONDARY))
                    .shadow_2xl()
                    .when_some(self.title, |el, title| {
                        let label = div().min_w_0().truncate().text_color(c(TEXT_PRIMARY));
                        let title = match title {
                            Title::Standard(title) => label.type_sm().font_weight(FontWeight::MEDIUM).child(title),
                            Title::Settings(title) => label.text_size(px(20.)).line_height(px(28.)).font_weight(FontWeight::SEMIBOLD).child(title),
                        };
                        el.child(
                            div()
                                .flex()
                                .flex_none()
                                .items_center()
                                .justify_between()
                                .gap(px(12.))
                                .map(|header| if settings {
                                    header.pl(px(20.)).pr(px(16.)).pt(px(16.)).pb(px(12.))
                                } else {
                                    header.h(px(44.)).pr(px(10.)).pl(px(16.)).pt(px(6.))
                                })
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(8.))
                                        .min_w_0()
                                        .children(self.leading)
                                        .child(title),
                                )
                                .children(close.take()),
                        )
                    })
                    .child(
                        div()
                            .id("modal-body")
                            .flex()
                            .flex_col()
                            .min_h_0()
                            .overflow_y_scroll()
                            .when(self.padded, |el| if settings { el.px(px(20.)).pb(px(20.)) } else { el.px(px(16.)).pb(px(bottom)).pt(px(if titled { 8. } else { 16. })) })
                            .children(self.body),
                    )
                    .when(matches!(self.size, ModalSize::Settings), |panel| {
                        panel.child(div().absolute().right(px(18.)).top(px(16.)).children(close))
                    })
                    .when(!self.footer.is_empty(), |el| {
                        // flex justify-end gap-2 border-t border-border-secondary px-4 py-3
                        el.child(
                            div()
                                .flex()
                                .flex_none()
                                .justify_end()
                                .items_center()
                                .gap(px(8.))
                                .when(!self.seamless, |footer| footer.border_t_1().border_color(c(BORDER_SECONDARY)))
                                .px(px(16.))
                                .pt(px(if self.seamless { 10. } else { 12. }))
                                .pb(px(12.))
                                .children(self.footer),
                        )
                    });
        div().absolute().inset_0().child(backdrop).child(
            div().absolute().inset_0().flex().items_center().justify_center().child(motion::enter_from("modal-enter", panel, motion::DIALOG, (0., 12.), cx)),
        )
    }
}
