#[cfg(not(feature = "distro"))]
use egui::{Align, ComboBox, Id, Label, ProgressBar, ScrollArea, TextStyle, vec2};
#[cfg(not(feature = "distro"))]
use egui_commonmark::{CommonMarkCache, CommonMarkViewer};
#[cfg(not(feature = "distro"))]
use log::warn;

use crate::app::App;
#[cfg(not(feature = "distro"))]
use egui::Response;
use egui::{RichText, Ui};

#[cfg(not(feature = "distro"))]
use super::changelog::{Changelog, Part};
#[cfg(not(feature = "distro"))]
use crate::{
    app::panels::lines::{checkbox_lines, checkboxes_width, group_margin, new_line, next_block},
    app::panels::sections::fit_list_arrow,
    components::update::BINARIES_NAME,
    miscs::width_txt,
    miscs::{height_txt_before_button, line_width, wrapped},
    utils::{
        constants::SPACE,
        errors::{ErrorButtons, ErrorFerris, WarnUpdateData},
    },
};

#[cfg(not(feature = "distro"))]
const UPDATE_OPTIONS: [&str; 3] = [
    "Notification for new updates",
    "Automatic updates",
    "Automatic restart",
];
#[cfg(not(feature = "distro"))]
const INSTALLED_VERSION: &str = "Currently installed version:    ";

impl App {
    pub fn show_settings_updates(&mut self, ui: &mut Ui) {
        #[cfg(feature = "distro")]
        {
            ui.horizontal_wrapped(|ui|{
            ui.label(RichText::new("Gupax has been installed by your distribution package manager.\nYou should update it from it.")
                    .color(crate::ORANGE));
                });
        }
        #[cfg(not(feature = "distro"))]
        ui.vertical(|ui| {
            self.update_progress(ui);
            ui.horizontal_wrapped(|ui| {
                self.update_all_widget(ui);
                ui.style_mut().override_text_style = Some(TextStyle::Button);
                let options = checkboxes_width(ui, &UPDATE_OPTIONS) + group_margin(ui);
                next_block(ui, options);
                ui.group(|ui| {
                    self.update_options(ui);
                });
            });
            // The changelog goes below the binaries when less than half of a full line fits
            // beside them.
            let versions = BINARIES_NAME.map(|name| {
                width_txt(
                    ui,
                    self.binaries_version.version_by_name(name),
                    &TextStyle::Body,
                )
            });
            let version = width_txt(ui, INSTALLED_VERSION, &TextStyle::Body)
                + versions.into_iter().fold(0.0, f32::max)
                + ui.spacing().item_spacing.x
                + group_margin(ui);
            let page = ui.available_width();
            let half = version.max(page / 2.0);
            let below = page - half < line_width(ui) / 2.0;
            let binaries = if below { page } else { half } - group_margin(ui);
            ui.horizontal_wrapped(|ui| {
                let mut picked = false;
                ui.vertical(|ui| {
                    for name in BINARIES_NAME {
                        picked |= self.binary_update_settings_widget(ui, name, binaries);
                    }
                });
                if below {
                    new_line(ui);
                }
                let heading = ui.vertical(|ui| self.view_changelog(ui, below)).inner;
                if picked {
                    // The heading can be in view while the lines below it are not.
                    let mut first_lines = heading.rect;
                    first_lines.max.y += ui.text_style_height(&TextStyle::Body) * 8.0;
                    ui.scroll_to_rect(first_lines, below.then_some(Align::TOP));
                }
            });
        });
    }

    // Returns the heading of the changelog.
    #[cfg(not(feature = "distro"))]
    fn view_changelog(&mut self, ui: &mut Ui, below: bool) -> Response {
        let changelog = ui.group(|ui| {
            ui.vertical_centered(|ui| {
                if let Some(changelog) = &self.changelog_selected {
                    let heading = ui.group(|ui| {
                        ui.heading("Changelog");
                        ui.label(
                            RichText::new(format!(
                                "{}\n{}\n{}",
                                changelog.binary, changelog.version, changelog.date,
                            ))
                            .text_style(TextStyle::Button),
                        );
                    });
                    // A scroll area always starts at the left. This column has the width of the
                    // changelog, so that the changelog is centered.
                    let width = line_width(ui).min(ui.available_width());
                    let column = vec2(width, ui.available_height());
                    // Each version has its own scroll position: a new one starts at its first line.
                    let version = Id::new((&changelog.binary, &changelog.version));
                    ui.allocate_ui(column, |ui| {
                        let cache = &mut self.markdown_cache;
                        let mut notes = |ui: &mut Ui| changelog_notes(ui, &changelog.parts, cache);
                        ui.push_id(version, |ui| {
                            // Below the binaries, the changelog scrolls with the page.
                            if below {
                                notes(ui);
                            } else {
                                let area = ScrollArea::vertical();
                                area.auto_shrink([false, true]).show(ui, notes);
                            }
                        });
                    });
                    heading.response
                } else {
                    ui.group(|ui| {
                        ui.heading("Changelog");
                        ui.label(
                            "Click on a refresh button and then on a version to see the changelog",
                        );
                    })
                    .response
                }
            })
        });
        changelog.inner.inner
    }
    #[cfg(not(feature = "distro"))]
    fn update_progress(&mut self, ui: &mut Ui) {
        ui.group(|ui| {
            ui.vertical_centered(|ui| {
                let updating = self.update.lock().unwrap().updating;
                ui.add_enabled_ui(updating, |ui| {
                    let prog = self.update.lock().unwrap().prog;
                    let msg = format!("{}\n{}{}", self.update.lock().unwrap().msg, prog, "%");
                    ui.label(wrapped(ui, msg));
                    if updating {
                        ui.spinner();
                    } else {
                        ui.label("...");
                    }
                    ui.add(ProgressBar::new(prog.round() / 100.0));
                });
            });
        });
    }
    #[cfg(not(feature = "distro"))]
    fn warn_downgrade(&mut self, name: &str) -> bool {
        let selected = parse_version(self.state.gupax.updates.selected_version_by_name(name));
        let current = parse_version(self.binaries_version.version_by_name(name));
        if selected < current {
            warn!("Trying to downgrade");
            let msg = if name != "gupax" {
                "You are trying to downgrade a binary. This is potentially dangerous as it is unsupported."
            } else {
                "You are trying to downgrade Gupax. This is really dangerous as you could loose the ability to upgrade it and be stuck on the old version. You would need to re-install it manually. You also could loose your saved configuration"
            };

            self.error_state.set(
                msg,
                ErrorFerris::Oops,
                ErrorButtons::WarnUpdate(WarnUpdateData {
                    yes_button: "Yes downgrade".to_string(),
                    no_button: "No Abort the downgrade".to_string(),
                    name: name.to_string(),
                }),
            );
            return false;
        }
        true
    }
    #[cfg(not(feature = "distro"))]
    pub fn warn_switch_beta(&mut self, name: &str) -> bool {
        if !self.binaries_version.version_by_name(name).contains("BETA")
            && self
                .state
                .gupax
                .updates
                .selected_version_by_name(name)
                .contains("BETA")
        {
            warn!("Trying to downgrade");
            let msg = "You are trying to update to a BETA. Do this only if you want to help test unstable software.";
            self.error_state.set(
                msg,
                ErrorFerris::Panic,
                ErrorButtons::WarnUpdate(WarnUpdateData {
                    yes_button: "Yes, switch to BETA".to_string(),
                    no_button: "No, stay in STABLE releases".to_string(),
                    name: name.to_string(),
                }),
            );
            return false;
        }
        true
    }
    #[cfg(not(feature = "distro"))]
    fn update_all_widget(&mut self, ui: &mut Ui) {
        ui.add_space(SPACE * 0.9);
        ui.group(|ui|{
            ui.vertical(|ui|{
        ui.add_space(SPACE);
        ui.horizontal(|ui|{
            ui.vertical(|ui|{
        ui.add_space(SPACE * 0.5);
                 let updating = self.update.lock().unwrap().updating;
        ui.add_enabled_ui(!updating, |ui|{
        if ui.button("Update Everything").on_hover_text("Update all binaries to the latest release").clicked() {
            self.update.update_all(
                BINARIES_NAME.into_iter().map(|s| s.to_string()).collect(),
                self.state.gupax.clone(),
                self.binaries_version.clone(),
                self.restart.clone(),
                self.xmrig.clone(),
            );
        }
        });
            });
        ui.add_space(SPACE );
        ui.checkbox(&mut self.state.gupax.updates.beta, "Beta").on_hover_text("Participate in pre-release. Check only if you want to test release to come before they are stabilized. You will experience bugs.");           
        });
        ui.add_space(SPACE * 0.5);
            });
        });
    }

    #[cfg(not(feature = "distro"))]
    fn binary_update_settings_widget(&mut self, ui: &mut Ui, name: &str, width: f32) -> bool {
        let group = ui.group(|ui| {
            ui.set_min_width(width);
            ui.heading(name);
            ui.horizontal(|ui| {
                let version = self.binaries_version.version_by_name(name);
                ui.label(INSTALLED_VERSION);
                ui.label(version);
            });
            let versions = ui.horizontal(|ui| {
                fit_list_arrow(ui);
                // egui centers a list on its line by this height.
                ui.spacing_mut().interact_size.y = height_txt_before_button(ui, &TextStyle::Body);
                self.refresh_versions_button(ui, name);
                let picked = self.list_versions(ui, name);
                self.update_binary_button(ui, name);
                picked
            });
            ui.spacing_mut().text_edit_width =
                width + SPACE - (ui.text_style_height(&TextStyle::Body) * 10.0);
            self.source_field(ui, name);
            versions.inner
        });
        group.inner
    }
    #[cfg(not(feature = "distro"))]
    fn refresh_versions_button(&mut self, ui: &mut Ui, name: &str) {
        let updating = self.update.lock().unwrap().updating;
        ui.add_enabled_ui(!updating, |ui| {
            if ui
                .button("Refresh")
                .on_hover_text("Refresh available versions")
                .clicked()
            {
                self.update.refresh_versions(
                    vec![name.to_string()],
                    self.state.gupax.clone(),
                    self.binaries_version.clone(),
                );
            }
        });
    }
    #[cfg(not(feature = "distro"))]
    fn update_binary_button(&mut self, ui: &mut Ui, name: &str) {
        let enable = !self
            .update
            .lock()
            .unwrap()
            .releases_by_name(name)
            .is_empty()
            && !self.update.lock().unwrap().updating;
        ui.add_enabled_ui(enable, |ui| {
            if ui
                .button("Update")
                .on_hover_text("Update to the selected version")
                .clicked()
                && self.warn_downgrade(name)
                && self.warn_switch_beta(name)
            {
                self.update.update_version(
                    vec![name.to_string()],
                    self.state.gupax.clone(),
                    self.binaries_version.clone(),
                    self.restart.clone(),
                    self.xmrig.clone(),
                );
            }
        });
    }
    #[cfg(not(feature = "distro"))]
    fn list_versions(&mut self, ui: &mut Ui, name: &str) -> bool {
        let mut picked = false;
        let selected_version = self.state.gupax.updates.selected_version_by_name_mut(name);
        if !self
            .update
            .lock()
            .unwrap()
            .releases_by_name(name)
            .is_empty()
        {
            ComboBox::from_id_salt(format!("combo_version_{name}"))
                .selected_text(selected_version.to_string())
                .wrap_mode(egui::TextWrapMode::Extend)
                .height(
                    12.0 * (ui.text_style_height(&TextStyle::Button)
                        + (ui.spacing().button_padding.y * 2.0)
                        + ui.spacing().item_spacing.y),
                )
                .show_ui(ui, |ui| {
                    for release in self.update.lock().unwrap().releases_by_name(name) {
                        if ui
                            .selectable_value(
                                selected_version,
                                release.to_string(),
                                release.tag_name.clone(),
                            )
                            .clicked()
                        {
                            self.changelog_selected = Some(Changelog::new(name, release));
                            picked = true;
                        }
                    }
                });
        }
        picked
    }
    #[cfg(not(feature = "distro"))]
    fn source_field(&mut self, ui: &mut Ui, name: &str) {
        let repo = self.state.gupax.updates.source_by_name_mut(name);
        ui.horizontal(|ui|{
        ui.add_sized(
            [0.0, height_txt_before_button(ui, &TextStyle::Body)],
            Label::new("repository:     "),
        );
        ui.text_edit_singleline(repo).on_hover_text("repository from where the binary will be downloaded. Only github compatible API with specific name convention in releases for binaries are supported.\nExample: github.com/gupax-io/gupax");
        });
    }

    #[cfg(not(feature = "distro"))]
    pub fn update_options(&mut self, ui: &mut Ui) {
        let updates = &mut self.state.gupax.updates;
        let [notify, update, restart] = UPDATE_OPTIONS;
        let checkboxes = vec![
            (
                &mut updates.notification_update,
                notify.into(),
                Some(
                    "Checks for new updates every 24 hours and at each restart.\nDoes not apply them.\nRestart Gupax to apply changes.",
                ),
            ),
            (
                &mut updates.automatic_update,
                update.into(),
                Some(
                    "Apply for new updates automatically. It is done every 24h and at each restart\nRestart Gupax to apply changes.",
                ),
            ),
            (
                &mut updates.automatic_restart,
                restart.into(),
                Some(
                    "Gupax will be restarted at the end of an update.\nRestart Gupax to apply changes.",
                ),
            ),
        ];
        checkbox_lines(ui, checkboxes);
    }
}

#[cfg(not(feature = "distro"))]
fn changelog_notes(ui: &mut Ui, parts: &[Part], cache: &mut CommonMarkCache) {
    // The dark theme forces one color on all texts, links included.
    let visuals = ui.visuals_mut();
    visuals.widgets.noninteractive.fg_stroke.color = visuals.text_color();
    visuals.override_text_color = None;
    for (nr, part) in parts.iter().enumerate() {
        // The viewer takes the id of a table from its `Ui`, so each part needs its own.
        let mut draw = |ui: &mut Ui| {
            ui.push_id(nr, |ui| {
                CommonMarkViewer::new().show(ui, cache, &part.notes);
            });
        };
        if part.wide {
            ScrollArea::horizontal().id_salt(nr).show(ui, draw);
        } else {
            draw(ui);
        }
    }
}

#[cfg(any(test, not(feature = "distro")))]
fn parse_version(version: &str) -> Vec<u32> {
    let version = version.trim_start_matches('v');
    let (base, prerelease) = match version.split_once("-rc") {
        Some((base, rc)) => (base, Some(rc.parse().unwrap_or(0))),
        None => (version, None),
    };
    let mut version: Vec<u32> = base.split('.').map(|n| n.parse().unwrap_or(0)).collect();
    //   v2.0.0      -> [2,0,0, 1,0]
    //   v2.0.0-rc1  -> [2,0,0, 0,1]
    match prerelease {
        Some(rc) => version.extend([0, rc]),
        None => version.extend([1, 0]),
    }
    version
}

#[cfg(test)]
mod tests {
    use super::parse_version;

    fn is_downgrade(selected: &str, current: &str) -> bool {
        parse_version(selected) < parse_version(current)
    }

    #[test]
    fn parse_strips_v_prefix_and_splits_components() {
        // A "1,0" marker is appended to every final release (no pre-release).
        assert_eq!(parse_version("v4.16"), vec![4, 16, 1, 0]);
        assert_eq!(parse_version("v4.15.1"), vec![4, 15, 1, 1, 0]);
        assert_eq!(parse_version("v6.25.0"), vec![6, 25, 0, 1, 0]);
        assert_eq!(parse_version("v0.18.4.6"), vec![0, 18, 4, 6, 1, 0]);
        assert_eq!(parse_version("v2.0.1"), vec![2, 0, 1, 1, 0]);
    }

    #[test]
    fn parse_handles_missing_v_prefix() {
        assert_eq!(parse_version("4.16"), vec![4, 16, 1, 0]);
        assert_eq!(parse_version("0.18.4.5"), vec![0, 18, 4, 5, 1, 0]);
    }

    #[test]
    fn parse_release_candidate_marker() {
        assert_eq!(parse_version("v2.0.0-rc3"), vec![2, 0, 0, 0, 3]);
        assert_eq!(parse_version("v2.0.0-rc2"), vec![2, 0, 0, 0, 2]);
        assert_eq!(parse_version("v2.0.0"), vec![2, 0, 0, 1, 0]);
        assert!(is_downgrade("v2.0.0-rc2", "v2.0.0-rc3"));
        assert!(!is_downgrade("v2.0.0-rc3", "v2.0.0-rc2"));
        assert!(!is_downgrade("v2.0.0-rc3", "v2.0.0-rc3"));
        assert!(!is_downgrade("v2.0.0", "v2.0.0-rc3"));
        assert!(is_downgrade("v2.0.0-rc3", "v2.0.0"));
        assert!(is_downgrade("v1.3.11", "v2.0.0-rc3"));
    }

    #[test]
    fn p2pool_pre_release() {
        assert_eq!(parse_version("pre-release-v4.16"), vec![0, 16, 1, 0]);
    }

    #[test]
    fn upgrade_is_not_a_downgrade() {
        assert!(!is_downgrade("v4.16", "v4.15.1"));
        assert!(!is_downgrade("v4.15", "v4.14"));
        assert!(!is_downgrade("v4.15.1", "v4.15"));
        assert!(!is_downgrade("v6.26.0", "v6.25.0"));
        assert!(!is_downgrade("v6.22.3", "v6.22.2"));
        assert!(!is_downgrade("v6.23.0", "v6.22.3"));
        assert!(!is_downgrade("v0.18.5.0", "v0.18.4.6"));
        assert!(!is_downgrade("v0.18.4.6", "v0.18.4.5"));
        assert!(is_downgrade("v0.18.4.6", "v0.18.5.0"));
        assert!(is_downgrade("v0.18.4.5", "v0.18.4.6"));
        assert!(is_downgrade("v0.18.4.0", "v0.18.4.1"));
        assert!(!is_downgrade("v2.0.1", "v2.0.0"));
        assert!(!is_downgrade("v2.0.0", "v1.3.11"));
        assert!(!is_downgrade("v1.3.11", "v1.3.10"));
    }

    #[test]
    fn downgrade_is_detected() {
        assert!(is_downgrade("v4.15.1", "v4.16"));
        assert!(is_downgrade("v4.14", "v4.15"));
        assert!(is_downgrade("v4.15", "v4.15.1"));
        assert!(is_downgrade("v6.25.0", "v6.26.0"));
        assert!(is_downgrade("v6.22.2", "v6.22.3"));
        assert!(is_downgrade("v6.22.3", "v6.23.0"));
        assert!(is_downgrade("v2.0.0", "v2.0.1"));
        assert!(is_downgrade("v1.3.11", "v2.0.0"));
        assert!(is_downgrade("v1.3.10", "v1.3.11"));
    }

    #[test]
    fn same_version_is_not_a_downgrade() {
        assert!(!is_downgrade("v4.16", "v4.16"));
        assert!(!is_downgrade("v4.15.1", "v4.15.1"));
        assert!(!is_downgrade("v0.18.5.0", "v0.18.5.0"));
        assert!(!is_downgrade("v2.0.0-rc1", "v2.0.0-rc1"));
    }
}
