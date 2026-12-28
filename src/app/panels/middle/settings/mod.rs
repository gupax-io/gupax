use crate::app::App;
use crate::app::panels::lines::checkbox_lines;
use crate::app::panels::middle::*;
use crate::app::submenu_enum::SubmenuGupax;
use crate::components::update::check_binary_path;
use crate::disk::state::*;
use std::sync::Arc;
use std::sync::Mutex;
use strum::IntoEnumIterator;

mod advanced;
#[cfg(not(feature = "distro"))]
pub mod changelog;
mod updates;

impl App {
    pub fn show_settings(&mut self, ui: &mut egui::Ui) {
        match self.state.gupax.submenu {
            SubmenuGupax::Simple => self.show_settings_simple(ui),
            SubmenuGupax::Advanced => self.show_settings_advanced(ui),
            SubmenuGupax::Updates => self.show_settings_updates(ui),
        }
    }
    fn show_settings_simple(&mut self, ui: &mut egui::Ui) {
        ui.group(|ui| {
            ui.vertical_centered(|ui| {
                ui.add(Label::new(
                    RichText::new("Visible Processes")
                        .underline()
                        .color(LIGHT_GRAY),
                ))
            });
            ui.separator();
            self.process_options(ui);
        })
        .response
        .on_hover_text(
            "Show(checked) elements (Tab/Status column/bottom status) related to a process",
        );

        ui.group(|ui| {
            ui.vertical_centered(|ui| {
                ui.add(Label::new(
                    RichText::new("Default Behaviour")
                        .underline()
                        .color(LIGHT_GRAY),
                ))
            });
            ui.separator();
            self.auto_start_options(ui);
        });
    }
    pub fn notification_options(&mut self, ui: &mut Ui) {
        let enabled = &mut self.state.gupax.notifications;
        if list_options(ui, enabled, Notification::iter(), |n| Some(n.help_msg())) {
            // apply the settings immediately if they change
            self.notifications_api.lock().unwrap().notifications = enabled.clone();
        }
    }
    pub fn auto_start_options(&mut self, ui: &mut Ui) {
        let auto = &mut self.state.gupax.auto;
        let options = &AutoStart::ALL;
        let clicked = clicked_option(ui, options, |o| auto.is_enabled(o), |o| Some(o.help_msg()));
        let Some((option, on)) = clicked else {
            return;
        };
        auto.enable(option, on);
        // This also answers the question asked at the first close.
        if *option == AutoStart::HideToTray {
            self.state.gupax.asked_close_to_tray = true;
        }
    }
    pub fn process_options(&mut self, ui: &mut Ui) {
        let shown = &mut self.state.gupax.show_processes;
        list_options(ui, shown, ProcessName::having_tab(), |_| None);
    }
}

// Checkboxes of `entries`, ticked for the ones in `list`. Returns whether a click changed `list`.
fn list_options<T: Clone + Ord + ToString>(
    ui: &mut Ui,
    list: &mut Vec<T>,
    entries: impl IntoIterator<Item = T>,
    help: impl Fn(&T) -> Option<&str>,
) -> bool {
    let entries: Vec<T> = entries.into_iter().collect();
    let Some((entry, on)) = clicked_option(ui, &entries, |e| list.contains(e), help) else {
        return false;
    };
    if on {
        list.push(entry.clone());
        // reorganize in case the order was changed
        list.sort_unstable();
    } else {
        list.retain(|e| e != entry);
    }
    true
}

// Checkboxes of `options`. Returns the one clicked, with whether it is now ticked.
fn clicked_option<'a, T: ToString>(
    ui: &mut Ui,
    options: &'a [T],
    checked: impl Fn(&T) -> bool,
    help: impl Fn(&T) -> Option<&str>,
) -> Option<(&'a T, bool)> {
    ui.style_mut().override_text_style = Some(TextStyle::Button);
    let mut checked: Vec<bool> = options.iter().map(checked).collect();
    let checkboxes = checked.iter_mut().zip(options);
    let checkboxes = checkboxes.map(|(c, o)| (c, o.to_string().into(), help(o)));
    let clicked = checkbox_lines(ui, checkboxes.collect());
    clicked.map(|nr| (&options[nr], checked[nr]))
}
fn path_binary(
    path: &mut String,
    name: ProcessName,
    ui: &mut Ui,
    window_busy: bool,
    file_window: &Arc<Mutex<FileWindow>>,
) {
    // align correctly even with different length of name by adapting the space just after.
    let flex_space = " ".repeat(
        ProcessName::iter()
            .enumerate()
            .max_by(|(_, a), (_, b)| {
                a.to_string()
                    .len()
                    .partial_cmp(&b.to_string().len())
                    .expect("ProcessName should have values")
            })
            .expect("Iterator cant' be empty")
            .1
            .to_string()
            .len()
            - name.to_string().len()
            + 1,
    );
    let msg = format!(" {name}{flex_space}Binary Path");
    // need to precise the height of text or there will be an misalignment with the button if it's bigger than the text.
    let height =
        (ui.style().spacing.button_padding.y * 2.0) + ui.text_style_height(&TextStyle::Body);
    ui.horizontal(|ui| {
        if path.is_empty() {
            ui.add_sized(
                [0.0, height],
                Label::new(RichText::new(msg + " ➖").color(LIGHT_GRAY)),
            )
            .on_hover_text(name.msg_binary_path_empty());
        } else if !Gupax::path_is_file(path) {
            ui.add_sized(
                [0.0, height],
                Label::new(RichText::new(msg + " ❌").color(RED)),
            )
            .on_hover_text(name.msg_binary_path_not_file());
        } else if !check_binary_path(path, name) {
            ui.add_sized(
                [0.0, height],
                Label::new(RichText::new(msg + " ❌").color(RED)),
            )
            .on_hover_text(name.msg_binary_path_invalid());
        } else if !Gupax::path_is_executable(path) {
            ui.add_sized(
                [0.0, height],
                Label::new(RichText::new(msg + " ❌").color(RED)),
            )
            .on_hover_text(name.msg_binary_path_not_executable());
        } else {
            ui.add_sized(
                [0.0, height],
                Label::new(RichText::new(msg + " ✔").color(GREEN)),
            )
            .on_hover_text(name.msg_binary_path_ok());
        }
        ui.spacing_mut().text_edit_width = (ui.available_width() - SPACE).max(0.0);
        ui.add_enabled_ui(!window_busy, |ui| {
            if ui.button("Open").on_hover_text(GUPAX_SELECT).clicked() {
                Gupax::spawn_file_window_thread(
                    file_window,
                    name.file_type()
                        .expect("XvB process should not be called in a function related to path"),
                );
            }
            ui.text_edit_singleline(path)
                .on_hover_text(name.msg_path_edit());
        });
    });
}
