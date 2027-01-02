//! General and Appearance share the preview and segmented choices.
use super::*;
use crate::components::Tooltip;
use crate::settings_state::GeneralGroup;
use crate::ui::icon;

fn heading(text: &'static str) -> gpui::Div {
    div().text_size(px(16.)).font_weight(gpui::FontWeight::SEMIBOLD).text_color(c(TEXT_PRIMARY)).child(text)
}

fn choices<T: Copy + PartialEq + 'static, const N: usize>(
    options: [(T, &'static str, &'static str); N],
    current: T,
    cx: &mut Context<Workspace>,
    choose: fn(&mut Workspace, T, &mut Context<Workspace>),
) -> gpui::Div {
    div().flex().p(px(4.)).gap(px(4.)).rounded(px(10.)).bg(c(SURFACE_PRIMARY)).children(options.map(|(value, id, label)| {
        div()
            .id(id)
            .debug_selector(move || id.into())
            .flex_1()
            .flex()
            .items_center()
            .justify_center()
            .h(px(32.))
            .rounded(px(7.))
            .cursor_pointer()
            .text_13()
            .map(|tab| {
                if current == value {
                    tab.bg(c(SURFACE_ELEVATED)).text_color(c(TEXT_PRIMARY))
                } else {
                    tab.text_color(c(TEXT_SECONDARY)).hover(|s| s.bg(c(SURFACE_TERTIARY)).text_color(c(TEXT_PRIMARY)))
                }
            })
            .child(label)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.settings_focus.focus(window, cx);
                choose(this, value, cx);
            }))
    }))
}

impl Workspace {
    pub(super) fn render_general_settings(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = &self.preferences;
        let views = div().flex().gap(px(12.)).children(ViewMode::OPTIONS.map(|(mode, label)| {
            let id = match mode {
                ViewMode::List => "setting-view-list",
                ViewMode::Grid => "setting-view-grid",
            };
            let active = mode == p.default_view;
            let accent = self.accent_hex();
            div()
                .id(id)
                .debug_selector(move || id.into())
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(8.))
                .cursor_pointer()
                .p(px(8.))
                .border_1()
                .rounded(px(14.))
                .text_13()
                .map(|card| {
                    if active {
                        card.border_color(c(accent)).bg(alpha(accent, 0.08)).text_color(c(accent))
                    } else {
                        card.border_color(c(BORDER_PRIMARY)).bg(c(SURFACE_PRIMARY)).text_color(c(TEXT_PRIMARY)).hover(|s| s.border_color(c(TEXT_MUTED)))
                    }
                })
                .child(self.window_preview(window, mode, true))
                .child(label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.preferences.default_view = mode;
                    this.commit_preferences(cx);
                }))
        }));
        let start = SettingsRow::new("Start location").last(true).control(self.select(
            "setting-start",
            p.start_location,
            &StartLocation::OPTIONS,
            160.,
            cx,
            |this, value, cx| {
                this.preferences.start_location = value;
                this.commit_preferences(cx);
            },
        ));
        let group = self.settings_panel.general_group;
        let groups = choices(
            [
                (GeneralGroup::Display, "general-display", "Display"),
                (GeneralGroup::Folders, "general-folders", "Folders"),
                (GeneralGroup::Interaction, "general-interaction", "Interaction"),
            ],
            group,
            cx,
            |this, value, cx| {
                this.settings_panel.general_group = value;
                cx.notify();
            },
        );
        let rows = match group {
            GeneralGroup::Display => vec![
                SettingsRow::new("Show hidden files").control(self.preference_toggle("setting-hidden", p.show_hidden_files, |p| &mut p.show_hidden_files, cx)),
                SettingsRow::new("Show file extensions").control(self.preference_toggle(
                    "setting-extensions",
                    p.show_file_extensions,
                    |p| &mut p.show_file_extensions,
                    cx,
                )),
                SettingsRow::new("Remember view per folder").control(self.preference_toggle(
                    "setting-view-per-folder",
                    p.view_per_folder,
                    |p| &mut p.view_per_folder,
                    cx,
                )),
            ],
            GeneralGroup::Folders => vec![
                SettingsRow::new("Default sort").control(self.select("setting-sort", p.default_sort, &SortField::OPTIONS, 160., cx, |this, value, cx| {
                    this.preferences.default_sort = value;
                    this.commit_preferences(cx);
                })),
                SettingsRow::new("Sort direction").control(self.select(
                    "setting-sort-direction",
                    p.default_sort_direction,
                    &SortDir::OPTIONS,
                    160.,
                    cx,
                    |this, value, cx| {
                        this.preferences.default_sort_direction = value;
                        this.commit_preferences(cx);
                    },
                )),
                SettingsRow::new("Remember sort per folder").control(self.preference_toggle(
                    "setting-sort-per-folder",
                    p.sort_per_folder,
                    |p| &mut p.sort_per_folder,
                    cx,
                )),
            ],
            GeneralGroup::Interaction => vec![
                SettingsRow::new("Selection checkboxes").control(self.preference_toggle(
                    "setting-checkboxes",
                    p.selection_checkboxes,
                    |p| &mut p.selection_checkboxes,
                    cx,
                )),
                SettingsRow::new("Show details on hover").control(self.preference_toggle(
                    "setting-hover-details",
                    p.hover_details,
                    |p| &mut p.hover_details,
                    cx,
                )),
                #[cfg(target_os = "linux")]
                SettingsRow::new("Use BoxBox for Open and Save dialogs").control({
                    let workspace = cx.entity().downgrade();
                    Toggle::new("setting-picker", self.settings_panel.picker).accent(self.accent_hex()).disabled(self.settings_panel.busy).on_change(
                        move |on, _, _, cx| {
                            workspace.update(cx, |this, cx| this.set_picker(on, cx)).ok();
                        },
                    )
                }),
            ],
        };
        div().flex().flex_col().gap(px(12.)).child(heading("Default view")).child(views).child(start).child(groups).child(settings_rows(rows))
    }

    pub(super) fn sync_accent_field(&mut self, color: Option<u32>, cx: &mut Context<Self>) {
        let text = color.map(|color| format!("#{color:06x}")).unwrap_or_default();
        self.accent_field.update(cx, |field, cx| field.set_text(text, 0..7, cx));
        self.accent_invalid = false;
    }

    fn accent_palette(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = [
            ("Blue", ACCENT),
            ("Iris", 0x9780ff),
            ("Orchid", 0xcf70ee),
            ("Rose", 0xfb78aa),
            ("Coral", 0xff7866),
            ("Amber", 0xedaa44),
            ("Mint", 0x44cc99),
            ("Teal", 0x39bcd7),
        ];
        let swatches = div().flex().gap(px(4.)).children(colors.map(|(name, color)| {
            let active = color == self.accent_hex();
            div()
                .id(name)
                .debug_selector(move || format!("accent-{name}"))
                .tooltip(Tooltip::text(name))
                .size(px(34.))
                .cursor_pointer()
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .border_2()
                .border_color(alpha(color, if active { 1. } else { 0. }))
                .hover(move |s| s.border_color(c(color)))
                .child(
                    div()
                        .size(px(24.))
                        .rounded_full()
                        .bg(c(color))
                        .flex()
                        .items_center()
                        .justify_center()
                        .when(active, |swatch| swatch.child(icon("check", 16., alpha(0, 0.8)))),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.desktop_settings.custom_accent = Some(color);
                    this.desktop_settings.accent_from_wallpaper = false;
                    this.sync_accent_field(Some(color), cx);
                    this.save_desktop_settings(cx);
                }))
        }));
        let field = self.accent_field.clone();
        let focused = field.read(cx).is_focused(window);
        let custom = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(div().size(px(30.)).rounded(px(6.)).border_1().border_color(c(BORDER_PRIMARY)).bg(c(self.accent_hex())))
            .child(
                div()
                    .id("accent-color-input")
                    .debug_selector(|| "accent-color-input".into())
                    .w(px(104.))
                    .child(Input::new("").placeholder("#4a9eff").focused(focused).invalid(self.accent_invalid).editor(field)),
            )
            .when(self.desktop_settings.custom_accent.is_some() || self.accent_invalid || self.desktop_settings.accent != AccentColor::default(), |row| {
                row.child(Button::new("accent-default").label("Reset").variant(ButtonVariant::Secondary).on_click(cx.listener(|this, _, _, cx| {
                    this.desktop_settings.custom_accent = None;
                    this.desktop_settings.accent = AccentColor::default();
                    this.sync_accent_field(None, cx);
                    this.save_desktop_settings(cx);
                })))
            });
        div().flex().items_center().flex_wrap().justify_between().gap(px(10.)).child(swatches).child(custom)
    }

    pub(super) fn render_appearance_settings(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let preferences = &self.preferences;
        let settings = &self.desktop_settings;
        let background = Background::of(settings);
        let note = |text: String, color: u32| div().pb(px(8.)).text_xs_tw().text_color(c(color)).child(text);

        // What the window shows behind the files; each choice brings only its own options.
        let wallpaper = background == Background::Wallpaper;
        let background_row = div().flex().flex_wrap().gap(px(8.)).items_center().justify_between().child(heading("Background")).child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(self.select("setting-background", background, &Background::OPTIONS, 144., cx, |this, choice, cx| this.set_background(choice, cx)))
                .when(wallpaper, |row| {
                    row.child(
                        div().id("remove-wallpaper").tooltip(Tooltip::text("Remove wallpaper")).child(
                            Button::new("wallpaper-remove")
                                .icon("trash-2")
                                .size(ButtonSize::Icon)
                                .variant(ButtonVariant::Secondary)
                                .on_click(cx.listener(|this, _, _, cx| this.set_background(Background::Solid, cx))),
                        ),
                    )
                })
                .child(
                    Button::new("wallpaper-choose")
                        .label(if wallpaper { "Change" } else { "Choose wallpaper" })
                        .icon("image-plus")
                        .icon_color(self.accent_hex())
                        .variant(ButtonVariant::Secondary)
                        .on_click(cx.listener(|this, _, _, cx| this.choose_wallpaper(cx))),
                ),
        );
        let mut look = Vec::new();
        #[cfg(windows)]
        look.push(SettingsRow::new("Window controls in tab bar").control(self.preference_toggle(
            "setting-window-controls",
            preferences.window_controls_in_tab_bar,
            |p| &mut p.window_controls_in_tab_bar,
            cx,
        )));
        if wallpaper {
            look.push(SettingsRow::new("Wallpaper fit").control(self.select(
                "setting-wallpaper-fit",
                settings.wallpaper_fit,
                &WallpaperFit::OPTIONS,
                160.,
                cx,
                |this, fit, cx| {
                    this.desktop_settings.wallpaper_fit = fit;
                    this.save_desktop_settings(cx);
                },
            )));
            look.push(SettingsRow::new("Frosted glass").control(self.preference_toggle(
                "setting-frost",
                preferences.frosted_glass,
                |p| &mut p.frosted_glass,
                cx,
            )));
            look.push(SettingsRow::new("Tint panels with its colors").control(self.preference_toggle(
                "setting-tint",
                preferences.wallpaper_tint,
                |p| &mut p.wallpaper_tint,
                cx,
            )));
        }
        let look_note = match (&self.wallpaper, background) {
            (crate::workspace::appearance::WallpaperState::Failed(error), Background::Wallpaper) => Some(note(error.clone(), DANGER)),
            (_, Background::Transparent) => Some(note("The desktop shows through. Blur, if any, comes from your compositor.".into(), TEXT_SECONDARY)),
            _ => None,
        };

        // The accent can follow the wallpaper only while one is shown.
        let from_wallpaper = wallpaper && settings.accent_from_wallpaper;
        let accent = div().flex().items_center().justify_between().child(heading("Accent color")).when(wallpaper, |row| {
            row.child(
                choices([(true, "accent-wallpaper", "From wallpaper"), (false, "accent-custom", "Custom")], from_wallpaper, cx, |this, value, cx| {
                    this.desktop_settings.accent_from_wallpaper = value;
                    this.sync_accent_field(this.desktop_settings.custom_accent, cx);
                    this.save_desktop_settings(cx);
                })
                .w(px(246.)),
            )
        });
        let accent_note = match &self.wallpaper {
            _ if !from_wallpaper => None,
            crate::workspace::appearance::WallpaperState::Ready { accent: Some(_), .. } => None,
            crate::workspace::appearance::WallpaperState::Ready { accent: None, .. } => Some(format!(
                "Couldn’t match this wallpaper. Using {}.",
                if settings.custom_accent.is_some() { "your custom color" } else { "the default blue" }
            )),
            crate::workspace::appearance::WallpaperState::Failed(_) => None,
            _ => Some("Matching wallpaper…".to_string()),
        };

        // Selects are w-40.
        let mut icons = vec![SettingsRow::new("File icons").control(self.select(
            "setting-icons",
            preferences.file_icons,
            &IconStyle::OPTIONS,
            160.,
            cx,
            |this, value, cx| {
                this.preferences.file_icons = value;
                this.commit_preferences(cx);
            },
        ))];
        // Windows' own file icons already are the app's.
        #[cfg(target_os = "linux")]
        icons.push(SettingsRow::new("Files show their app's icon").control(self.preference_toggle(
            "setting-app-icons",
            preferences.app_icons,
            |p| &mut p.app_icons,
            cx,
        )));
        // They draw on BoxBox's own folder, not the theme's.
        if preferences.file_icons != IconStyle::System {
            icons.push(SettingsRow::new("Folders show what they hold").control(self.preference_toggle(
                "setting-folder-previews",
                preferences.folder_previews,
                |p| &mut p.folder_previews,
                cx,
            )));
        }
        icons.push(
            // The desktop's own setting also turns them off (`motion`).
            SettingsRow::new("Animations").control(self.preference_toggle("setting-animations", preferences.animations, |p| &mut p.animations, cx)),
        );
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(self.window_preview(window, preferences.default_view, false))
            .child(background_row)
            .when(!look.is_empty(), |panel| panel.child(settings_rows(look)))
            .when(cfg!(windows), |panel| {
                #[cfg(windows)]
                let panel = panel.when(self.integrated_window_controls != preferences.window_controls_in_tab_bar, |panel| {
                    panel.child(note("Restart BoxBox to apply the window controls setting.".into(), TEXT_SECONDARY))
                });
                panel
            })
            .when_some(look_note, |panel, note| panel.child(note))
            .child(accent)
            .when(!from_wallpaper, |panel| panel.child(self.accent_palette(window, cx)))
            .when_some(accent_note, |panel, text| panel.child(note(text, TEXT_SECONDARY)))
            .child(heading("Files and folders").mt(px(6.)))
            .child(settings_rows(icons))
    }
}
