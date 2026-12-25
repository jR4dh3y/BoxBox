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
                    .child(div().text_sm_tw().text_color(c(TEXT_PRIMARY)).child("S3-compatible storage"))
                    .child(self.settings_button("buckets-add".into(), "Add bucket".into(), true, cx, |this, cx| this.open_bucket_dialog(None, None, cx))),
            )
            .children(rows)
    }

    /// The bucket dialog's body and its confirm button.
    pub(crate) fn render_bucket_dialog(&self, dialog: &BucketDialog, window: &Window, cx: &mut Context<Self>) -> (AnyElement, AnyElement) {
        let note = |text: &'static str| div().text_xs_tw().text_color(c(TEXT_MUTED)).child(text);
        let field = |id: &'static str, label: &'static str, field: SettingsField, cx: &mut Context<Self>| self.settings_text_field(id, label, field, window, cx);
        let running = matches!(dialog.test, BucketTest::Running { .. });
        // A Save keeps the provider it tested, so it cannot change under it.
        let provider = match dialog.test.saving() {
            true => self.locked_select("bucket-service", dialog.service, &Kind::OPTIONS, 220.).into_any_element(),
            false => self.select("bucket-service", dialog.service, &Kind::OPTIONS, 220., cx, |this, kind, cx| this.choose_bucket_service(kind, cx)).into_any_element(),
        };
        // Only what this provider needs to find the bucket.
        let place = match dialog.service {
            Kind::Aws => div().child(field("settings-bucket-region", "Region", SettingsField::BucketRegion, cx)).child(note("Shown beside the bucket in the Amazon S3 console, such as us-east-1.")),
            Kind::R2 => div().child(field("settings-bucket-account", "Account ID", SettingsField::BucketAccount, cx)).child(note("On the R2 page of your Cloudflare dashboard.")),
            Kind::Backblaze => div()
                .child(field("settings-bucket-region", "Region", SettingsField::BucketRegion, cx))
                .child(note("Part of the bucket’s endpoint: s3.us-west-004.backblazeb2.com is us-west-004.")),
            Kind::Wasabi => div().child(field("settings-bucket-region", "Region", SettingsField::BucketRegion, cx)).child(note("Shown beside the bucket in the Wasabi console, such as us-east-1.")),
            Kind::Other => div()
                .child(field("settings-bucket-endpoint", "Endpoint URL", SettingsField::BucketEndpoint, cx))
                .child(note("The address of your MinIO or other S3-compatible server."))
                .child(div().pt(px(10.)).child(field("settings-bucket-region", "Region (optional)", SettingsField::BucketRegion, cx)))
                .child(note("Leave it empty unless your server asks for one.")),
        }
        .flex()
        .flex_col()
        .gap(px(4.));
        let tested = match dialog.test {
            BucketTest::Running { .. } => Some("Testing the connection…"),
            BucketTest::Passed => Some("Connected. BoxBox can see what is in this bucket."),
            BucketTest::Idle | BucketTest::Failed => None,
        };
        let body = div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(div().text_xs_tw().text_color(c(TEXT_SECONDARY)).child("Storage provider"))
                    .child(provider),
            )
            .child(place)
            .child(field("settings-bucket-name", "Bucket", SettingsField::BucketName, cx))
            .child(field("settings-bucket-key-id", "Access key ID", SettingsField::BucketKeyId, cx))
            .child(field("settings-bucket-secret", "Secret access key", SettingsField::BucketSecret, cx))
            .child(note("Find these in your storage provider’s dashboard under API keys."))
            .child(field("settings-bucket-folder", "Folder (optional)", SettingsField::BucketFolder, cx))
            .child(note("Shows only this folder of the bucket."))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(
                        div().debug_selector(|| "bucket-test".into()).child(
                            Button::new("bucket-test")
                                .label("Test connection")
                                .variant(ButtonVariant::Secondary)
                                .disabled(running)
                                .on_click(cx.listener(|this, _, _, cx| this.test_bucket(false, cx))),
                        ),
                    )
                    .children(tested.map(|tested| div().debug_selector(|| "bucket-tested".into()).text_13().text_color(c(TEXT_SECONDARY)).child(tested))),
            )
            .child(note("Your keys stay on this computer. Files go straight between this computer and your storage provider, never through a BoxBox server."))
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
