use crate::app::App;
use crate::app::panels::lines::checkbox_lines;
use crate::app::panels::middle::common::state_edit_field::path_row;
use crate::app::panels::middle::*;
use crate::app::panels::sections::Section;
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

const VISIBLE_PROCESSES: &str =
    "Show(checked) elements (Tab/Status column/bottom status) related to a process";

impl App {
    pub fn show_settings(&mut self, ui: &mut egui::Ui) {
        match self.state.gupax.submenu {
            SubmenuGupax::Simple => self.show_settings_simple(ui),
            SubmenuGupax::Advanced => self.show_settings_advanced(ui),
            SubmenuGupax::Updates => self.show_settings_updates(ui),
        }
    }
    fn show_settings_simple(&mut self, ui: &mut egui::Ui) {
        let shown = Section::new("Visible Processes").help(VISIBLE_PROCESSES);
        shown.show(ui, |ui| self.process_options(ui));
        Section::new("Default Behaviour").show(ui, |ui| self.auto_start_options(ui));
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
        list_options(ui, shown, ProcessName::having_tab(), |_| {
            Some(VISIBLE_PROCESSES)
        });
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
    file_window: &Arc<Mutex<FileWindow>>,
) {
    let state = if path.is_empty() {
        ("➖", LIGHT_GRAY, name.msg_binary_path_empty())
    } else if !Gupax::path_is_file(path) {
        ("❌", RED, name.msg_binary_path_not_file())
    } else if !check_binary_path(path, name) {
        ("❌", RED, name.msg_binary_path_invalid())
    } else if !Gupax::path_is_executable(path) {
        ("❌", RED, name.msg_binary_path_not_executable())
    } else {
        ("✔", GREEN, name.msg_binary_path_ok())
    };
    let file_type = name.file_type();
    let file_type =
        file_type.expect("XvB process should not be called in a function related to path");
    let mut help = name.msg_path_edit().to_owned();
    if state.1 != GREEN {
        help = format!("{}\n\n{help}", state.2);
    }
    let path = (path, help.as_str());
    path_row(ui, &name.to_string(), state, path, (file_type, file_window));
}
