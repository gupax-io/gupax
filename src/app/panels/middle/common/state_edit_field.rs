// Gupax
//
// Copyright (c) 2024-2025 Cyrix126
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program.  If not, see <https://www.gnu.org/licenses/>.

use std::ops::RangeInclusive;
use std::sync::{Arc, Mutex};

use egui::{Color32, RichText, Slider, TextEdit, Ui};

use crate::app::panels::sections::slider_row;
use crate::app::panels::sections::{field_help, row, text_edit};
use crate::components::gupax::{FileType, FileWindow};
use crate::disk::state::Gupax;
use crate::{GREEN, GUPAX_SELECT, LIGHT_GRAY, NODE_DB_DIR, NODE_DB_PATH_EMPTY, NODE_PATH_OK, RED};
use crate::{P2POOL_IN, P2POOL_OUT};
use crate::{XMRIG_KEEPALIVE, XMRIG_TLS};

pub const LEAST_SLIDER: f32 = 80.0;
const PEERS: RangeInclusive<u16> = 2..=450;

pub fn peers_and_log_rows(
    ui: &mut Ui,
    out_peers: &mut u16,
    in_peers: &mut u16,
    log_level: &mut u16,
    log_max: u16,
    log_help: &str,
) {
    let label = |name| format!("{name} peers [{}-{}]", PEERS.start(), PEERS.end());
    let slider = Slider::new(out_peers, PEERS);
    slider_row(ui, &label("Out"), P2POOL_OUT, slider);
    let slider = Slider::new(in_peers, PEERS);
    slider_row(ui, &label("In"), P2POOL_IN, slider);
    let slider = Slider::new(log_level, 0..=log_max);
    slider_row(ui, &format!("Log level [0-{log_max}]"), log_help, slider);
}

pub fn tls_row(ui: &mut Ui, tls: &mut bool, keepalive: &mut bool) {
    row(ui, "Connection", |ui| {
        ui.checkbox(tls, "TLS").on_hover_text(XMRIG_TLS);
        ui.checkbox(keepalive, "Keepalive")
            .on_hover_text(XMRIG_KEEPALIVE);
    });
}

/// The state of a path: its mark, its color and what it means.
pub type PathState<'a> = (&'a str, Color32, &'a str);

/// A row with `path`, its state and a button that opens the file window.
pub fn path_row(
    ui: &mut Ui,
    label: &str,
    (mark, color, meaning): PathState,
    (path, help): (&mut String, &str),
    (file_type, file_window): (FileType, &Arc<Mutex<FileWindow>>),
) {
    row(ui, RichText::new(label).color(color), |ui| {
        let window_busy = file_window.lock().unwrap().thread;
        ui.add_enabled_ui(!window_busy, |ui| {
            let field = text_edit(ui, TextEdit::singleline(path));
            field_help(ui, field, path, help);
        });
        ui.label(RichText::new(mark).color(color))
            .on_hover_text(meaning);
        ui.add_enabled_ui(!window_busy, |ui| {
            if ui.button("Open").on_hover_text(GUPAX_SELECT).clicked() {
                Gupax::spawn_file_window_thread(file_window, file_type);
            }
        });
    });
}

pub fn path_db_row(ui: &mut Ui, path: &mut String, file_window: &Arc<Mutex<FileWindow>>) {
    let state = if path.is_empty() {
        ("➖", LIGHT_GRAY, NODE_DB_PATH_EMPTY)
    } else if !Gupax::path_is_dir(path) {
        ("❌", RED, NODE_DB_DIR)
    } else {
        ("✔", GREEN, NODE_PATH_OK)
    };
    let window = (FileType::NodeDB, file_window);
    path_row(ui, "Directory", state, (path, state.2), window);
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Context, RawInput, Shape};

    #[test]
    fn name_of_a_wrong_path_is_red() {
        let (mut path, file_window) = ("missing".to_owned(), FileWindow::new());
        let output = Context::default().run_ui(RawInput::default(), |ui| {
            let window = (FileType::NodeDB, &file_window);
            path_row(ui, "Node", ("❌", RED, ""), (&mut path, ""), window);
        });
        let texts = output.shapes.iter().filter_map(|shape| match &shape.shape {
            Shape::Text(text) => Some(text.galley.clone()),
            _ => None,
        });
        let name = texts.into_iter().find(|text| text.text() == "Node");
        let color = name.unwrap().job.sections[0].format.color;
        output.drop_without_applying_deltas();
        assert_eq!(color, RED);
    }
}
