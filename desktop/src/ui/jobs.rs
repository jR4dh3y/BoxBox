//! `desktop/TransferJobs.svelte`: running and finished transfers, under the notices.

use gpui::{div, prelude::*, px, AnyElement, Context, FontWeight, SharedString};

use super::{icon, TextScale};
use crate::components::{ProgressBar, ProgressSize, ProgressVariant};
use crate::format::file_size;
use crate::progress::Reading;
use crate::theme::*;
use crate::workspace::jobs::{Job, JobState};
use crate::workspace::Workspace;

/// The bar under a job.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Bar {
    /// The job ended without finishing.
    Hidden,
    /// 0–100.
    Share(f32),
    /// Only items of unknown size are under way, such as a Google Doc being converted.
    Unknown,
}

/// `jobProgressLabel` and the bar.
fn job_status(job: &Job) -> (String, Bar, u32) {
    match &job.state {
        JobState::Running => {
            let (label, bar) = running_status(job.progress.reading(), job.moving);
            (label, bar, TEXT_MUTED)
        }
        JobState::Done => ("Done".into(), Bar::Share(100.), SUCCESS),
        JobState::Failed(message) => (message.clone(), Bar::Hidden, DANGER),
        JobState::Cancelled => ("Cancelled".into(), Bar::Hidden, TEXT_MUTED),
    }
}

/// A running job's line: a share of the bytes known ahead, and how many of
/// unknown size arrived so far, which have no share to show.
fn running_status(reading: Reading, moving: bool) -> (String, Bar) {
    match reading {
        Reading::Starting => (verb(moving).into(), Bar::Share(0.)),
        Reading::SoFar(0) => (verb(moving).into(), Bar::Unknown),
        Reading::SoFar(so_far) => (format!("{} so far", file_size(so_far)), Bar::Unknown),
        Reading::Measured { total, so_far, .. } => {
            let percent = reading.percent().unwrap_or_default();
            let label = format!("{}% of {}", percent.floor(), file_size(total));
            let label = match so_far.filter(|bytes| *bytes > 0) {
                Some(so_far) => format!("{label} · {} so far", file_size(so_far)),
                None => label,
            };
            (label, Bar::Share(percent as f32))
        }
    }
}

fn verb(moving: bool) -> &'static str {
    if moving { "Moving…" } else { "Copying…" }
}

/// `transferSummary`.
fn summary(jobs: &[Job]) -> String {
    let running: Vec<&Job> = jobs.iter().filter(|job| matches!(job.state, JobState::Running)).collect();
    let plural = |count: usize| if count == 1 { "" } else { "s" };
    if !running.is_empty() {
        let (done, total) = running.iter().fold((0, 0), |(done, total), job| (done + job.progress.done(), total + job.progress.total()));
        let so_far = running.iter().filter_map(|job| job.progress.so_far()).reduce(|sum, bytes| sum + bytes);
        let noun = format!("{} transfer{}", running.len(), plural(running.len()));
        return match Reading::new(done, total, so_far).percent() {
            Some(percent) => format!("{noun} · {}%", percent.floor()),
            None => format!("{noun} in progress"),
        };
    }
    let failed = jobs.iter().filter(|job| matches!(job.state, JobState::Failed(_))).count();
    if failed > 0 {
        return format!("{failed} transfer{} failed", plural(failed));
    }
    format!("{} transfer{} finished", jobs.len(), plural(jobs.len()))
}

impl Workspace {
    pub(crate) fn render_jobs(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.jobs.is_empty() {
            return div().into_any_element();
        }
        let finished = self.jobs.iter().any(|job| !matches!(job.state, JobState::Running));
        let rows = self
            .jobs
            .iter()
            .map(|job| {
                let (status, bar, status_color) = job_status(job);
                let running = matches!(job.state, JobState::Running);
                let id = job.id;
                let bar = match bar {
                    Bar::Hidden => None,
                    Bar::Share(value) => Some(ProgressBar::new(value)),
                    Bar::Unknown => Some(ProgressBar::unknown(SharedString::from(format!("job-sweep-{id}")))),
                };
                let shows_bar = bar.is_some();
                let group = SharedString::from(format!("job-{id}"));
                let glyph = if job.moving { "folder-input" } else { "copy" };
                // flex gap-3 border-b px-3 py-2; the type icon doubles as cancel or dismiss
                div()
                    .flex()
                    .gap(px(12.))
                    .border_b_1()
                    .border_color(c(BORDER_SECONDARY))
                    .px(px(12.))
                    .py(px(8.))
                    .child(
                        div()
                            .id(SharedString::from(format!("job-button-{id}")))
                            .group(group.clone())
                            .w(px(36.))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(4.))
                            .bg(c(SURFACE_ELEVATED))
                            .cursor_pointer()
                            .hover(|style| style.bg(alpha(DANGER, 0.2))).active(crate::components::pressed)
                            .child(div().group_hover(group.clone(), |style| style.invisible()).child(icon(glyph, 16., c(TEXT_SECONDARY))))
                            .child(div().absolute().invisible().group_hover(group, |style| style.visible()).child(icon("x", 16., c(DANGER))))
                            .on_click(cx.listener(move |this, _, _, cx| this.cancel_or_dismiss_job(id, cx))),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(4.))
                            .child(
                                div()
                                    .flex()
                                    .min_w_0()
                                    .gap(px(6.))
                                    .child(div().flex_1().min_w_0().truncate().text_13().text_color(c(TEXT_PRIMARY)).child(job.title.clone()))
                                    .child(div().max_w(px(150.)).truncate().text_xs_tw().text_color(c(TEXT_MUTED)).child(format!("→ {}", job.folder))),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(12.))
                                    .when_some(bar, |line, bar| {
                                        line.child(div().flex_1().child(bar.size(ProgressSize::Sm).variant(if running { ProgressVariant::Default } else { ProgressVariant::Success })))
                                    })
                                    .child(
                                        div()
                                            .when(!shows_bar, |label| label.flex_1().min_w_0())
                                            .when(shows_bar, |label| label.flex_none())
                                            .truncate()
                                            .text_size(px(11.))
                                            .text_color(c(status_color))
                                            .child(status),
                                    ),
                            ),
                    )
            })
            .collect::<Vec<_>>();
        // rounded-lg border bg-surface-secondary text-xs shadow-2xl
        div()
            .id("transfer-jobs")
            .rounded(px(8.))
            .border_1()
            .border_color(c(BORDER_PRIMARY))
            .bg(c(SURFACE_SECONDARY))
            .overflow_hidden()
            .shadow_2xl()
            .child(
                // h-9 justify-between border-b bg-surface-primary pr-1.5 pl-3
                div()
                    .flex()
                    .h(px(36.))
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .border_b_1()
                    .border_color(c(BORDER_SECONDARY))
                    .bg(c(SURFACE_PRIMARY))
                    .pr(px(6.))
                    .pl(px(12.))
                    .child(div().truncate().text_13().font_weight(FontWeight::MEDIUM).text_color(c(TEXT_PRIMARY)).child(summary(&self.jobs)))
                    .when(finished, |header| {
                        header.child(
                            div()
                                .id("jobs-clear")
                                .flex_none()
                                .rounded(px(4.))
                                .px(px(8.))
                                .py(px(4.))
                                .text_xs_tw()
                                .text_color(c(TEXT_SECONDARY))
                                .cursor_pointer()
                                .hover(|style| style.bg(c(SURFACE_ELEVATED)).text_color(c(TEXT_PRIMARY))).active(crate::components::pressed)
                                .child("Clear finished")
                                .on_click(cx.listener(|this, _, _, cx| this.clear_finished_jobs(cx))),
                        )
                    }),
            )
            .child(div().id("jobs-list").max_h(px(256.)).overflow_y_scroll().children(rows))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_job_of_unknown_size_sweeps_and_counts_its_bytes_so_far() {
        let mib = 1 << 20;
        assert_eq!(running_status(Reading::Starting, false), ("Copying…".into(), Bar::Share(0.)));
        assert_eq!(running_status(Reading::SoFar(0), true), ("Moving…".into(), Bar::Unknown), "a conversion asked for, before its first byte");
        assert_eq!(running_status(Reading::SoFar(3 * mib), false), ("3 MB so far".into(), Bar::Unknown));
        assert_eq!(running_status(Reading::Measured { done: 5, total: 10, so_far: None }, false), ("50% of 10 B".into(), Bar::Share(50.)));
        assert_eq!(running_status(Reading::Measured { done: 10, total: 10, so_far: Some(0) }, false), ("99% of 10 B".into(), Bar::Share(99.)));
        assert_eq!(running_status(Reading::Measured { done: 10, total: 10, so_far: Some(3 * mib) }, false), ("99% of 10 B · 3 MB so far".into(), Bar::Share(99.)));
    }
}
