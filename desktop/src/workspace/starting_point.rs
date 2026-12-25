//! "Choose a starting point": the card the first launch on a profile opens
//! with, and Add location in the sidebar, which offers the same places later,
//! and a bucket.
//! Whether the card was answered is read with the desktop settings at launch
//! and saved with them.

use gpui::{App, Context, KeyBinding, Window};

use crate::settings_state::{SettingsDialog, StartingPoint};
use crate::ui::SettingsField;
use crate::workspace::{rclone_drives, SettingsSection, Workspace};

gpui::actions!(starting_point, [NextChoice, PreviousChoice, TakeChoice]);

/// Tab and the arrows move between the choices; Enter or Space takes one.
pub fn bind_keys(cx: &mut App) {
    let context = Some("StartingPoint");
    cx.bind_keys([
        KeyBinding::new("tab", NextChoice, context),
        KeyBinding::new("down", NextChoice, context),
        KeyBinding::new("shift-tab", PreviousChoice, context),
        KeyBinding::new("up", PreviousChoice, context),
        KeyBinding::new("enter", TakeChoice, context),
        KeyBinding::new("space", TakeChoice, context),
    ]);
}

/// Which card is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StartingPointCard {
    /// The first launch: Use local files and Skip for now as well.
    FirstRun,
    /// Add location: only places to add, S3-compatible storage too, and Close.
    AddLocation,
}

/// What a card offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Choice {
    LocalFiles,
    Server,
    GoogleDrive,
    Bucket,
}

/// The open card, and the choice the keyboard is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct OpenCard {
    pub(crate) card: StartingPointCard,
    pub(crate) highlighted: Option<Choice>,
}

impl Workspace {
    /// The first launch's card, after the window's first frame: work spawned
    /// while the window opens runs once that frame is painted, so the folder
    /// paints as soon as it would without the card. rclone's Google Drives,
    /// which Connect Google Drive can offer, are looked for once the first
    /// frames are past, as saved rclone locations connect: starting rclone
    /// forks this process.
    pub(crate) fn offer_starting_point(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            this.update(cx, |this, cx| {
                this.starting_point = Some(OpenCard { card: StartingPointCard::FirstRun, highlighted: None });
                cx.notify();
            })
            .ok();
            cx.background_executor().timer(rclone_drives::AFTER_LAUNCH).await;
            this.update(cx, |this, cx| {
                if this.starting_point.is_some() {
                    this.look_for_rclone(cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// Add location in the sidebar. The focus leaves any field, so the card's
    /// keys reach it. rclone is looked for in the background, as the Google
    /// Drive screen does, so its Google Drives can offer Connect Google Drive.
    pub(crate) fn open_add_location(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.starting_point = Some(OpenCard { card: StartingPointCard::AddLocation, highlighted: None });
        self.look_for_rclone(cx);
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    /// What `card` offers, top to bottom. Only Add location offers a bucket.
    pub(crate) fn starting_choices(&self, card: StartingPointCard) -> Vec<Choice> {
        let first_run = card == StartingPointCard::FirstRun;
        let remotes = self.rclone.offered(&self.desktop_settings.rclone_drives);
        let google = self.google_drives.connect_offered(&remotes).then_some(Choice::GoogleDrive);
        let local = first_run.then_some(Choice::LocalFiles);
        let bucket = (!first_run).then_some(Choice::Bucket);
        local.into_iter().chain([Choice::Server]).chain(google).chain(bucket).collect()
    }

    /// Whether the card is open with no dialog over it, so its keys are its own.
    pub(crate) fn starting_point_on_top(&self) -> bool {
        self.starting_point.is_some() && self.confirm.is_none() && self.devices.prompt.is_none() && self.questions.is_empty()
    }

    /// Moves the keyboard to the next choice, or the previous one, round the ends.
    pub(crate) fn step_choice(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(open) = self.starting_point else { return };
        let choices = self.starting_choices(open.card);
        let at = open.highlighted.and_then(|choice| choices.iter().position(|&each| each == choice));
        let next = match (at, forward) {
            (None, true) => 0,
            (None, false) => choices.len() - 1,
            (Some(at), true) => (at + 1) % choices.len(),
            (Some(at), false) => (at + choices.len() - 1) % choices.len(),
        };
        self.starting_point = Some(OpenCard { highlighted: Some(choices[next]), ..open });
        cx.notify();
    }

    /// Enter or Space: the choice the keyboard is on, while it is still offered.
    pub(crate) fn take_choice(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = self.starting_point else { return };
        if let Some(choice) = open.highlighted.filter(|choice| self.starting_choices(open.card).contains(choice)) {
            self.choose_starting_point(choice, window, cx);
        }
    }

    /// Skip for now, Close, the card's ✕ and Escape. The first launch's card
    /// is answered for good, whatever puts it away.
    pub(crate) fn close_starting_point(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.starting_point = None;
        if self.desktop_settings.starting_point == StartingPoint::Unanswered {
            self.desktop_settings.starting_point = StartingPoint::Answered;
            self.save_desktop_settings(cx);
        }
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    pub(crate) fn choose_starting_point(&mut self, choice: Choice, window: &mut Window, cx: &mut Context<Self>) {
        self.close_starting_point(window, cx);
        match choice {
            // The folder or the Overview the window opened on stays.
            Choice::LocalFiles => {}
            Choice::Server => self.open_add_server(cx),
            Choice::GoogleDrive => self.open_google_sign_in(None, cx),
            Choice::Bucket => self.open_bucket_dialog(None, None, cx),
        }
    }

    /// Settings → Connections, at Add server connection.
    pub(crate) fn open_add_server(&mut self, cx: &mut Context<Self>) {
        self.settings_open = true;
        self.settings_section = SettingsSection::Connections;
        self.open_settings_dialog(
            SettingsDialog::EditConnection { index: None },
            &[(SettingsField::First, String::new()), (SettingsField::Second, String::new()), (SettingsField::Code, String::new())],
            cx,
        );
    }
}
