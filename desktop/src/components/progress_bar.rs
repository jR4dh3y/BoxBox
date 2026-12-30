//! `lib/components/ui/ProgressBar.svelte`, with a known value or sweeping
//! while the amount of work is unknown.

use std::time::Duration;

use gpui::{div, prelude::*, px, relative, AnimationExt as _, App, Window};

use crate::theme::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ProgressVariant {
    Default,
    Info,
    Success,
    Warning,
    Danger,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ProgressSize {
    Sm,
    Md,
}

/// `animate-progress-sweep`: once across the track.
const SWEEP: Duration = Duration::from_millis(1400);

/// How much of the bar is filled.
enum Fill {
    /// 0–100.
    Percent(f32),
    /// Unknown: a third of the bar sweeps across, animated under this id.
    Unknown(gpui::ElementId),
}

#[derive(IntoElement)]
pub struct ProgressBar {
    fill: Fill,
    variant: ProgressVariant,
    size: ProgressSize,
    /// The empty part's colour; the default suits a bar on the page, not on a raised card.
    track: u32,
    /// Grows from empty to its value when it appears, keyed by this id.
    grow: Option<gpui::ElementId>,
}

impl ProgressBar {
    pub fn new(percent: f32) -> Self {
        Self::filled(Fill::Percent(percent.clamp(0., 100.)))
    }

    /// For work whose amount is unknown, as the web bar without a value.
    pub fn unknown(id: impl Into<gpui::ElementId>) -> Self {
        Self::filled(Fill::Unknown(id.into()))
    }

    fn filled(fill: Fill) -> Self {
        Self { fill, variant: ProgressVariant::Default, size: ProgressSize::Md, track: SURFACE_ELEVATED, grow: None }
    }

    pub fn variant(mut self, variant: ProgressVariant) -> Self {
        self.variant = variant;
        self
    }

    pub fn size(mut self, size: ProgressSize) -> Self {
        self.size = size;
        self
    }

    pub fn track(mut self, track: u32) -> Self {
        self.track = track;
        self
    }

    /// Grows from empty to its value each time it appears, as a gauge does.
    pub fn grow(mut self, id: impl Into<gpui::ElementId>) -> Self {
        self.grow = Some(id.into());
        self
    }
}

impl RenderOnce for ProgressBar {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let fill = match self.variant {
            ProgressVariant::Default => ACCENT,
            ProgressVariant::Info => INFO,
            ProgressVariant::Success => SUCCESS,
            ProgressVariant::Warning => WARNING,
            ProgressVariant::Danger => DANGER,
        };
        // track: relative w-full rounded-full bg-surface-elevated h-1 (sm) / h-2 (md); fill: h-full rounded-full
        div()
            .relative()
            .w_full()
            .h(px(match self.size {
                ProgressSize::Sm => 4.,
                ProgressSize::Md => 8.,
            }))
            .overflow_hidden()
            .rounded_full()
            .bg(c(self.track))
            .child(match self.fill {
                Fill::Percent(percent) => {
                    let share = percent / 100.;
                    let bar = div().h_full().w(relative(share)).rounded_full().bg(c(fill));
                    match self.grow.filter(|_| super::motion::enabled(cx)) {
                        Some(id) => bar
                            .with_animation(id, gpui::Animation::new(super::motion::GROW).with_easing(super::motion::ease_out_quint), move |bar, t| bar.w(relative(share * t)))
                            .into_any_element(),
                        None => bar.into_any_element(),
                    }
                }
                // absolute inset-y-0 w-1/3 opacity-70, sweeping from -33% to 100%; still and whole at 40% without motion.
                Fill::Unknown(id) => {
                    let bar = div().absolute().top_0().bottom_0().rounded_full().bg(c(fill));
                    match super::motion::enabled(cx) {
                        true => bar
                            .w(relative(1. / 3.))
                            .opacity(0.7)
                            .with_animation(id, gpui::Animation::new(SWEEP).repeat().with_easing(super::motion::ease_in_out), |bar, t| bar.left(relative(t * 4. / 3. - 1. / 3.)))
                            .into_any_element(),
                        false => bar.w_full().opacity(0.4).into_any_element(),
                    }
                }
            })
    }
}
