//! Settings → Connections → S3-compatible storage: the buckets added on this
//! computer, the dialog that adds one (a provider preset, what that provider
//! asks for, the keys, and a test before anything is kept), and removing one.

use gpui::{div, prelude::*, px, AnyElement, Context, Window};

use super::{SettingsField, TextScale};
use crate::components::{Button, ButtonVariant};
use crate::s3::service::Kind;
use crate::settings_state::{BucketDialog, BucketTest, SettingsDialog};
use crate::theme::*;
use crate::workspace::buckets::{BucketState, ROUTE};
use crate::workspace::Workspace;

impl Workspace {
    /// The section: a button to add a bucket, then a row per bucket.
    pub(crate) fn render_buckets(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let rows: Vec<_> = self
            .desktop_settings
            .buckets
            .clone()
            .into_iter()
            .map(|bucket| {
                let status = match self.buckets.state(&bucket.id) {
                    Some(BucketState::Connected(_)) => ROUTE.to_string(),
                    Some(BucketState::Unreachable { reason, .. } | BucketState::NoKey(reason)) => reason.clone(),
                    Some(BucketState::Checking(_)) | None => "Connecting…".to_string(),
                };
                let mut place = vec![bucket.service.kind().name().to_string()];
                place.extend(bucket.host());
                if !bucket.folder.is_empty() {
                    place.push(format!("/{}", bucket.folder));
                }
                let (open_id, remove_id) = (format!("bucket-open-{}", bucket.id), format!("bucket-remove-{}", bucket.id));
                let (opened, removed) = (bucket.clone(), bucket.clone());
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(10.))
                    .py(px(8.))
                    .border_b_1()
                    .border_color(c(BORDER_SECONDARY))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .child(div().text_13().text_color(c(TEXT_PRIMARY)).truncate().child(bucket.label()))
                            .child(div().text_xs_tw().text_color(c(TEXT_SECONDARY)).truncate().child(place.join(" · ")))
                            .child(div().text_xs_tw().text_color(c(TEXT_MUTED)).truncate().child(status)),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .child(self.settings_button(open_id, "Open".into(), true, cx, move |this, cx| this.open_bucket(opened.clone(), cx)))
                            .child(self.settings_button(remove_id, "Remove from BoxBox".into(), true, cx, move |this, cx| {
                                this.settings_panel.dialog = Some(SettingsDialog::RemoveBucket { id: removed.id.clone(), label: removed.label() });
                                this.settings_panel.error = None;
                                cx.notify();
                            })),
                    )
            })
            .collect();
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .pt(px(12.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(super::settings::provider_label("logos/amazon-s3.png", "S3-compatible storage"))
                    .child(self.settings_button("buckets-add".into(), "Add bucket".into(), true, cx, |this, cx| this.open_bucket_dialog(None, None, cx))),
            )
            .children(rows)
    }

    pub(super) fn bucket_test_button(&self, dialog: &BucketDialog, cx: &mut Context<Self>) -> impl IntoElement {
        div().debug_selector(|| "bucket-test".into()).mr_auto().child(
            Button::new("bucket-test-connection")
                .label("Test connection")
                .variant(ButtonVariant::Secondary)
                .disabled(matches!(dialog.test, BucketTest::Running { .. }))
                .on_click(cx.listener(|this, _, _, cx| this.test_bucket(false, cx))),
        )
    }

    pub(crate) fn render_bucket_dialog(&self, dialog: &BucketDialog, window: &Window, cx: &mut Context<Self>) -> (AnyElement, AnyElement) {
        let running = matches!(dialog.test, BucketTest::Running { .. });
        let provider = match dialog.test.saving() {
            true => self.locked_select("bucket-service", dialog.service, &Kind::OPTIONS, 188.).into_any_element(),
            false => self.select("bucket-service", dialog.service, &Kind::OPTIONS, 188., cx, Self::choose_bucket_service).into_any_element(),
        };
        let compact = window.viewport_size().height < px(515.);
        let field = |id, label, field| {
            div().flex_1().min_w_0().child(self.settings_text_field(id, label, field, window, cx))
        };
        let group = || div().flex().flex_col().gap(px(if compact { 5. } else { 10. }))
            .rounded(px(10.)).bg(c(SURFACE_PRIMARY)).px(px(12.)).py(px(if compact { 5. } else { 12. }));
        let row = || div().flex().items_end().gap(px(10.));
        let location = group()
            .child(row()
                .child(div().flex().flex_col().gap(px(4.))
                    .child(div().text_xs_tw().text_color(c(TEXT_SECONDARY)).child("Provider"))
                    .child(provider))
                .child(match dialog.service {
                    Kind::R2 => field("settings-bucket-account", "Account ID", SettingsField::BucketAccount),
                    Kind::Other => field("settings-bucket-region", "Region (optional)", SettingsField::BucketRegion),
                    _ => field("settings-bucket-region", "Region", SettingsField::BucketRegion),
                }))
            .when(dialog.service == Kind::Other, |section| section.child(
                div().child(self.settings_text_field("settings-bucket-endpoint", "Endpoint URL", SettingsField::BucketEndpoint, window, cx))
            ))
            .child(row()
                .child(field("settings-bucket-name", "Bucket", SettingsField::BucketName))
                .child(field("settings-bucket-folder", "Folder (optional)", SettingsField::BucketFolder)));
        let credentials = if compact && dialog.service == Kind::Other {
            group().child(row()
                .child(field("settings-bucket-key-id", "Access key ID", SettingsField::BucketKeyId))
                .child(field("settings-bucket-secret", "Secret access key", SettingsField::BucketSecret)))
        } else {
            group()
                .child(self.settings_text_field("settings-bucket-key-id", "Access key ID", SettingsField::BucketKeyId, window, cx))
                .child(self.settings_text_field("settings-bucket-secret", "Secret access key", SettingsField::BucketSecret, window, cx))
        };
        let tested = match dialog.test {
            BucketTest::Running { .. } => Some("Testing the connection…"),
            BucketTest::Passed => Some("Connected"),
            BucketTest::Idle | BucketTest::Failed => None,
        };
        let body = div()
            .flex()
            .flex_col()
            .gap(px(if compact { 6. } else { 10. }))
            .child(location)
            .child(credentials)
            .when_some(tested, |body, text| body.child(div().debug_selector(|| "bucket-tested".into()).text_13().text_color(c(TEXT_SECONDARY)).child(text)))
            .into_any_element();
        let confirm = div()
            .debug_selector(|| "bucket-add".into())
            .child(
                Button::new("bucket-add")
                    .label(if dialog.editing.is_some() { "Save" } else { "Add bucket" })
                    .variant(ButtonVariant::Primary)
                    .disabled(running)
                    .on_click(cx.listener(|this, _, _, cx| this.test_bucket(true, cx))),
            )
            .into_any_element();
        (body, confirm)
    }
}
