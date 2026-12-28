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

use egui::{Color32, Label, RichText, Slider, TextEdit};
use egui::{Response, TextStyle, Ui};

use crate::app::panels::lines::{
    checkbox_lines, group_margin, next_separated_block, width_beside_slider, width_checkbox,
};
use crate::app::panels::sections::{field_help, row, text_edit};
use crate::components::gupax::{FileType, FileWindow};
use crate::disk::state::Gupax;
use crate::miscs::height_txt_before_button;
use crate::miscs::width_txt;
use crate::regex::Regexes;
use crate::{
    GREEN, GUPAX_SELECT, LIGHT_GRAY, NODE_DB_DIR, NODE_DB_PATH_EMPTY, NODE_PATH_OK, RED, SPACE,
};
use crate::{P2POOL_IN, P2POOL_OUT};
use crate::{XMRIG_KEEPALIVE, XMRIG_TLS};

pub const LEAST_SLIDER: f32 = 80.0;
const PEERS: RangeInclusive<u16> = 2..=450;

pub fn peers_and_log_sliders(
    ui: &mut Ui,
    out_peers: &mut u16,
    in_peers: &mut u16,
    log_level: &mut u16,
    log_max: u16,
    log_help: &str,
) {
    // The group keeps its width when a number gets longer, and the sliders have the same length.
    ui.set_min_width(ui.available_width());
    let longest = PEERS.end().to_string();
    ui.add_space(SPACE);
    let slider = Slider::new(out_peers, PEERS);
    slider_field(ui, &peers_text("Out peers"), P2POOL_OUT, &longest, slider);
    ui.add_space(SPACE);
    let slider = Slider::new(in_peers, PEERS);
    slider_field(ui, &peers_text("In peers "), P2POOL_IN, &longest, slider);
    ui.add_space(SPACE);
    let log = format!("Log level [ 0-{log_max} ]:");
    let slider = Slider::new(log_level, 0..=log_max);
    slider_field(ui, &log, log_help, &longest, slider);
}

fn peers_text(name: &str) -> String {
    format!("{name} [{}-{}]:", PEERS.start(), PEERS.end())
}

pub fn least_peers_and_log_width(ui: &Ui) -> f32 {
    width_txt(ui, &peers_text("Out peers"), &TextStyle::Body)
        + LEAST_SLIDER
        + ui.spacing().item_spacing.x
        + width_beside_slider(ui, &PEERS.end().to_string(), "")
        + group_margin(ui)
}

pub fn slider_state_field(
    ui: &mut Ui,
    description: &str,
    hover_msg: &str,
    field: &mut u16,
    range: RangeInclusive<u16>,
) -> Response {
    let longest = range.end().to_string();
    let slider = Slider::new(field, range);
    slider_field(ui, description, hover_msg, &longest, slider)
}

/// A slider that fills the rest of its line. `longest` is the longest number it can show.
pub fn slider_field(
    ui: &mut Ui,
    description: &str,
    hover_msg: &str,
    longest: &str,
    slider: Slider,
) -> Response {
    ui.horizontal(|ui| {
        ui.add_sized(
            [0.0, height_txt_before_button(ui, &TextStyle::Body)],
            Label::new(description),
        );
        let number = width_beside_slider(ui, longest, "");
        ui.spacing_mut().slider_width = (ui.available_width() - number).max(LEAST_SLIDER);
        ui.add_sized(
            [0.0, height_txt_before_button(ui, &TextStyle::Body)],
            slider,
        )
        .on_hover_text(hover_msg)
    })
    .inner
}

/// The TLS and Keepalive options of a miner, after the fields of a wrapping row.
pub fn tls_options(ui: &mut Ui, tls: &mut bool, keepalive: &mut bool) {
    const TLS: &str = "TLS Connection";
    let widest = width_checkbox(ui, TLS, &TextStyle::Body);
    next_separated_block(ui, widest);
    let tls = (tls, TLS.into(), Some(XMRIG_TLS));
    let keepalive = (keepalive, "Keepalive".into(), Some(XMRIG_KEEPALIVE));
    checkbox_lines(ui, vec![tls, keepalive]);
}

pub struct StateTextEdit<'a> {
    description: &'a str,
    max_ch: u8,
    help_msg: &'a str,
    validations: &'a [fn(&str) -> bool],
    text_edit_width: f32,
    text_style: TextStyle,
}
#[allow(unused)]
impl<'a> StateTextEdit<'a> {
    pub fn new(ui: &Ui) -> Self {
        StateTextEdit {
            description: "",
            max_ch: 30,
            help_msg: "",
            validations: &[],
            text_edit_width: ui.text_style_height(&TextStyle::Body) * 18.0,
            text_style: TextStyle::Body,
        }
    }
    pub fn build(self, ui: &mut Ui, state_field: &mut String) -> bool {
        self.build_response(ui, state_field).0
    }
    pub fn build_response(self, ui: &mut Ui, state_field: &mut String) -> (bool, Response) {
        let mut valid = false;
        let field = ui.horizontal_centered(|ui| {
            let color;
            let symbol;
            let mut input_validated = true;
            for v in self.validations {
                if !v(state_field) {
                    input_validated = false;
                }
            }
            if state_field.is_empty() {
                symbol = "➖";
                color = Color32::LIGHT_GRAY;
            } else if input_validated {
                symbol = "✔";
                color = Color32::from_rgb(100, 230, 100);
                valid = true;
            } else {
                symbol = "❌";
                color = Color32::from_rgb(230, 50, 50);
            }
            let chars = state_field.chars().count();
            let (len, inside_space) = match self.max_ch {
                x if x >= 100 => (format!("{chars:03}"), ""),
                10..99 => (format!("{chars:02}"), " "),
                _ => (format!("{chars}"), "  "),
            };
            let text = format!(
                "{}[{}{}/{}{}]{}",
                self.description, inside_space, len, self.max_ch, inside_space, symbol
            );
            ui.add_sized(
                [0.0, height_txt_before_button(ui, &self.text_style)],
                Label::new(RichText::new(text).color(color)),
            );
            // allocate the size to leave half of the total width free.
            ui.spacing_mut().text_edit_width = self.text_edit_width;
            ui.add(TextEdit::singleline(state_field).char_limit(self.max_ch.into()))
                .on_hover_text(self.help_msg)
        });
        (valid, field.inner)
    }
    pub fn description(mut self, description: &'a str) -> Self {
        self.description = description;
        self
    }
    pub fn max_ch(mut self, max_ch: u8) -> Self {
        self.max_ch = max_ch;
        self
    }
    pub fn help_msg(mut self, help_msg: &'a str) -> Self {
        self.help_msg = help_msg;
        self
    }
    pub fn validations(mut self, validations: &'a [fn(&str) -> bool]) -> Self {
        self.validations = validations;
        self
    }
    pub fn text_style(mut self, text_style: TextStyle) -> Self {
        self.text_style = text_style;
        self
    }
    pub fn text_edit_width(mut self, text_edit_width: f32) -> Self {
        self.text_edit_width = text_edit_width;
        self
    }
    pub fn text_edit_width_half_left(mut self, ui: &Ui) -> Self {
        self.text_edit_width = ui.available_width() / 2.0;
        self
    }
    pub fn text_edit_width_same_as_max_ch(mut self, ui: &Ui) -> Self {
        self.text_edit_width = ui.text_style_height(&self.text_style) * self.max_ch as f32;
        self
    }
}

// path to choose
pub fn path_db_field(ui: &mut Ui, path: &mut String, file_window: &Arc<Mutex<FileWindow>>) {
    ui.horizontal(|ui| {
        let (symbol, color, hover) = if path.is_empty() {
            ("➖", LIGHT_GRAY, NODE_DB_PATH_EMPTY)
        } else if !Gupax::path_is_dir(path) {
            ("❌", RED, NODE_DB_DIR)
        } else {
            ("✔", GREEN, NODE_PATH_OK)
        };
        let text = ["Node Database Directory ", symbol].concat();
        ui.add_sized(
            [0.0, height_txt_before_button(ui, &TextStyle::Body)],
            Label::new(RichText::new(text).color(color)),
        );
        let window_busy = file_window.lock().unwrap().thread;
        ui.add_enabled_ui(!window_busy, |ui| {
            if ui.button("Open").on_hover_text(GUPAX_SELECT).clicked() {
                Gupax::spawn_file_window_thread(file_window, FileType::NodeDB);
            }
            ui.spacing_mut().text_edit_width = ui.available_width();
            ui.text_edit_singleline(path).on_hover_text(hover);
        });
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

pub fn monero_address_field(address: &mut String, ui: &mut Ui, hover: &str) {
    ui.group(|ui| {
        let len = format!("{:02}", address.chars().count());
        let (text, color) = if address.is_empty() {
            (format!("Monero Address [{len}/95] ➖"), Color32::LIGHT_GRAY)
        } else if Regexes::addr_ok(address) {
            (
                format!("Monero Address [{len}/95] ✔"),
                Color32::from_rgb(100, 230, 100),
            )
        } else {
            (
                format!("Monero Address [{len}/95] ❌"),
                Color32::from_rgb(230, 50, 50),
            )
        };
        ui.style_mut().spacing.text_edit_width = ui.available_width();
        ui.vertical_centered(|ui| {
            ui.label(RichText::new(text).color(color));
            // ui.set_max_width(95.0 * 3.0);
            ui.add_space(SPACE);
            ui.add(
                TextEdit::hint_text(TextEdit::singleline(address), "4...")
                    .char_limit(95)
                    .horizontal_align(egui::Align::Center),
            )
            .on_hover_text(hover);
        });
    });
}

#[cfg(test)]
mod tests {
    use super::{StateTextEdit, monero_address_field};
    use egui::{Context, Event, Key, Modifiers, RawInput, Ui};

    // [at] places the cursor before the text is typed.
    fn type_in(field: &mut String, at: Key, text: &str, show: fn(&mut Ui, &mut String)) {
        let ctx = Context::default();
        let key = |key| Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        for events in [
            vec![],
            vec![key(Key::Tab)],
            vec![key(at)],
            vec![Event::Text(text.to_string())],
        ] {
            let input = RawInput {
                events,
                ..Default::default()
            };
            ctx.run_ui(input, |ui| show(ui, field))
                .drop_without_applying_deltas();
        }
    }

    fn shows(field: &mut String, text: &str, show: fn(&mut Ui, &mut String)) -> bool {
        let ctx = Context::default();
        ctx.enable_accesskit();
        let mut output = ctx.run_ui(RawInput::default(), |ui| show(ui, field));
        let update = output.platform_output.accesskit_update.take().unwrap();
        output.drop_without_applying_deltas();
        (update.nodes.iter()).any(|(_, node)| node.value() == Some(text))
    }

    #[test]
    fn field_takes_characters_up_to_its_limit() {
        let show = |ui: &mut Ui, field: &mut String| {
            StateTextEdit::new(ui).max_ch(5).build(ui, field);
        };
        let mut field = "3333".to_string();
        type_in(&mut field, Key::End, "é", show);
        assert_eq!(field, "3333é");
        type_in(&mut field, Key::Home, "é", show);
        assert_eq!(field, "3333é");
        assert!(shows(&mut field, "[  5/5  ]✔", show));
    }

    #[test]
    fn address_field_takes_characters_up_to_95() {
        let show = |ui: &mut Ui, address: &mut String| monero_address_field(address, ui, "");
        let mut address = "4".repeat(94);
        type_in(&mut address, Key::End, "é", show);
        assert_eq!(address, "4".repeat(94) + "é");
        type_in(&mut address, Key::Home, "é", show);
        assert_eq!(address, "4".repeat(94) + "é");
        assert!(shows(&mut address, "Monero Address [95/95] ❌", show));
    }
}
