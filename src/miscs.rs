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

//---------------------------------------------------------------------------------------------------- Misc functions

// Get absolute [Gupax] binary path
use std::fmt::Write;
use std::time::Duration;
#[cold]
#[inline(never)]
pub fn get_exe() -> Result<String, std::io::Error> {
    match std::env::current_exe() {
        Ok(path) => Ok(path.display().to_string()),
        Err(err) => {
            error!("Couldn't get absolute Gupax PATH");
            Err(err)
        }
    }
}

// Get absolute [Gupax] directory path
#[cold]
#[inline(never)]
pub fn get_exe_dir() -> Result<String, std::io::Error> {
    match std::env::current_exe() {
        Ok(mut path) => {
            path.pop();
            Ok(path.display().to_string())
        }
        Err(err) => {
            error!("Couldn't get exe basepath PATH");
            Err(err)
        }
    }
}

// Clean any [gupax_update_.*] directories
// The trailing random bits must be exactly 10 alphanumeric characters
#[cfg(target_family = "windows")]
#[cold]
#[inline(never)]
pub fn clean_dir() -> Result<(), anyhow::Error> {
    use log::{info, warn};
    use regex::Regex;
    let regex = Regex::new("^gupax_update_[A-Za-z0-9]{10}$").unwrap();
    for entry in std::fs::read_dir(get_exe_dir()?)? {
        let entry = entry?;
        if !entry.path().is_dir() {
            continue;
        }
        if Regex::is_match(
            &regex,
            entry
                .file_name()
                .to_str()
                .ok_or_else(|| anyhow::Error::msg("Basename failed"))?,
        ) {
            let path = entry.path();
            match std::fs::remove_dir_all(&path) {
                Ok(_) => info!("Remove [{}] ... OK", path.display()),
                Err(e) => warn!("Remove [{}] ... FAIL ... {}", path.display(), e),
            }
        }
    }
    Ok(())
}

// Print disk files to console
#[cold]
#[inline(never)]
pub fn print_disk_file(path: &PathBuf) {
    match std::fs::read_to_string(path) {
        Ok(string) => {
            print!("{string}");
            exit(0);
        }
        Err(e) => {
            error!("{e}");
            exit(1);
        }
    }
}

// Prints the GupaxP2PoolApi files.
#[cold]
#[inline(never)]
pub fn print_gupax_p2pool_api(gupax_p2pool_api: &Arc<Mutex<GupaxP2poolApi>>) {
    let mut api = gupax_p2pool_api.lock().unwrap();
    if let Err(e) = api.read_all_files_and_update() {
        error!("{e}");
        exit(1);
    }
    println!(
        "{}\nTotal payouts | {}\nTotal XMR     | {} ({} Atomic Units)",
        api.log,
        api.payout_u64,
        api.xmr,
        api.xmr.to_u64()
    );
    exit(0);
}

/// Decode an embedded PNG icon into RGBA pixels, width and height.
pub fn icon_rgba(bytes: &[u8]) -> (Vec<u8>, u32, u32) {
    let icon = image::load_from_memory(bytes)
        .expect("Failed to read icon bytes")
        .to_rgba8();
    let (width, height) = icon.dimensions();
    (icon.into_raw(), width, height)
}

#[inline]
pub fn cmp_f64(a: f64, b: f64) -> std::cmp::Ordering {
    match (a <= b, a >= b) {
        (false, true) => std::cmp::Ordering::Greater,
        (true, false) => std::cmp::Ordering::Less,
        (true, true) => std::cmp::Ordering::Equal,
        _ => std::cmp::Ordering::Less,
    }
}
// Free functions.

use crate::disk::gupax_p2pool_api::GupaxP2poolApi;
use crate::helper::ProcessName;
use egui::TextStyle;
use egui::Ui;
use jiff::Zoned;
use log::error;
use reqwest_middleware::ClientWithMiddleware;
use std::path::PathBuf;
use std::process::exit;
use std::sync::Arc;
use std::sync::Mutex;

//---------------------------------------------------------------------------------------------------- Use
use crate::constants::*;

//----------------------------------------------------------------------------------------------------
#[cold]
#[inline(never)]
// Clamp the scaling resolution `f32` to a known good `f32`.
pub fn clamp_scale(scale: f32) -> f32 {
    // Make sure it is finite.
    if !scale.is_finite() {
        return APP_DEFAULT_SCALE;
    }

    // Clamp between valid range.
    scale.clamp(APP_MIN_SCALE, APP_MAX_SCALE)
}
pub fn output_console(output: &mut String, msg: &str, p_name: ProcessName) {
    if let Err(e) = writeln!(output, "{}{msg}", datetimeonsole()) {
        error!(
            "{} Watchdog | GUI status write failed: {e}",
            p_name.log_name()
        );
    }
}
pub fn output_console_without_time(output: &mut String, msg: &str, p_name: ProcessName) {
    if let Err(e) = writeln!(output, "{msg}") {
        error!(
            "{} Watchdog | GUI status write failed: {e}",
            p_name.log_name()
        );
    }
}
fn datetimeonsole() -> String {
    format!("[{}]  ", Zoned::now().strftime("%Y-%m-%d %H:%M:%S%.3f"))
}

pub fn client() -> ClientWithMiddleware {
    client_with(reqwest::Client::new())
}
// The API of a process that Gupax watches, whose watchdog asks again at its next pass.
pub fn local_client() -> ClientWithMiddleware {
    reqwest::Client::new().into()
}
// Adds retries to [client].
pub fn client_with(client: reqwest::Client) -> ClientWithMiddleware {
    reqwest_middleware::ClientBuilder::new(client)
        .with(reqwest_retry::RetryTransientMiddleware::new_with_policy(
            reqwest_retry::policies::ExponentialBackoff::builder()
                .retry_bounds(Duration::from_secs(1), Duration::from_secs(4))
                .build_with_total_retry_duration(Duration::from_secs(8)),
        ))
        .build()
}
/// to get the right height that a text must take before a button to be aligned in the center correctly.
pub fn height_txt_before_button(ui: &Ui, style: &TextStyle) -> f32 {
    ui.style().spacing.button_padding.y * 2.0 + ui.text_style_height(style)
}
pub fn width_txt(ui: &Ui, text: &str, style: &TextStyle) -> f32 {
    let font = style.resolve(ui.style());
    let color = egui::Color32::PLACEHOLDER;
    let text = ui.painter().layout_no_wrap(text.to_owned(), font, color);
    text.size().x
}

pub trait DisabledHover {
    /// Shows `text` when the pointer is on the visible part of a disabled widget. egui also shows
    /// it on the hidden part, over what covers it.
    fn on_disabled_hover_text_in_view(self, text: impl Into<egui::WidgetText>) -> Self;
}

impl DisabledHover for egui::Response {
    #[allow(clippy::disallowed_methods)]
    fn on_disabled_hover_text_in_view(self, text: impl Into<egui::WidgetText>) -> Self {
        if self
            .ctx
            .rect_contains_pointer(self.layer_id, self.interact_rect)
        {
            self.on_disabled_hover_text(text)
        } else {
            self
        }
    }
}

/// Width of [`TEXT_LINE_CHARS`] characters in the font `ui` draws text with.
pub fn line_width(ui: &Ui) -> f32 {
    line_width_in(ui, &egui::FontSelection::Default.resolve(ui.style()))
}

fn line_width_in(ui: &Ui, font: &egui::FontId) -> f32 {
    // Gupax draws text in monospace fonts.
    let char_width = ui.ctx().fonts_mut(|fonts| fonts.glyph_width(font, '0'));
    TEXT_LINE_CHARS as f32 * char_width
}

/// Lays out `text` on lines of [`TEXT_LINE_CHARS`] characters, or of the width left if it is less.
pub fn wrapped(ui: &Ui, text: impl Into<egui::WidgetText>) -> Arc<egui::Galley> {
    let (font, valign) = (egui::FontSelection::Default, ui.text_valign());
    let job = text.into().into_layout_job(ui.style(), font, valign);
    let mut job = Arc::unwrap_or_clone(job);
    let line = line_width_in(ui, &job.sections[0].format.font_id);
    job.wrap.max_width = line.min(ui.available_width());
    job.halign = ui.layout().horizontal_placement();
    ui.fonts_mut(|fonts| fonts.layout_job(job))
}

#[cfg(test)]
mod tests {
    use super::{output_console, wrapped};
    use crate::helper::ProcessName;
    use egui::{Align, Context, Direction, Layout, RawInput, RichText, Shape, TextStyle, vec2};

    #[test]
    fn a_message_of_gupax_starts_with_its_time_in_the_console() {
        let mut console = String::new();
        output_console(&mut console, "message", ProcessName::P2pool);
        let shape = console.replace(|c: char| c.is_ascii_digit(), "0");
        assert_eq!(shape, "[0000-00-00 00:00:00.000]  message\n");
    }

    // Length of the longest line of a label, in characters of its `style`. The label is in an
    // area as wide as `chars` characters of the default style.
    fn label_chars(text: &str, style: TextStyle, chars: f32, layout: Layout) -> f32 {
        let ctx = Context::default();
        crate::inits::init_text_styles(&ctx, 1.0);
        let mut char_width = 0.0;
        let output = ctx.run_ui(RawInput::default(), |ui| {
            let glyph = |style: &TextStyle| {
                let font = style.resolve(ui.style());
                ui.fonts_mut(|fonts| fonts.glyph_width(&font, '0'))
            };
            char_width = glyph(&style);
            let area = vec2(chars * glyph(&TextStyle::Body), ui.available_height());
            ui.allocate_ui_with_layout(area, layout, |ui| {
                let text = RichText::new(text).text_style(style.clone());
                ui.label(wrapped(ui, text));
            });
        });
        let galley = |clipped: &egui::epaint::ClippedShape| match &clipped.shape {
            Shape::Text(text) => Some(text.galley.size().x),
            _ => None,
        };
        let width = output.shapes.iter().find_map(galley).unwrap();
        output.drop_without_applying_deltas();
        width / char_width
    }

    #[test]
    fn a_label_in_a_wide_area_wraps_at_70_characters() {
        let layout = Layout::top_down(Align::Min);
        let width = label_chars(&"a ".repeat(100), TextStyle::Body, 200.0, layout);
        assert_eq!(width.round(), 70.0);
    }

    #[test]
    fn a_label_in_a_narrower_area_wraps_at_its_edge() {
        let layout = Layout::top_down(Align::Min);
        let width = label_chars(&"a ".repeat(100), TextStyle::Body, 30.5, layout);
        assert_eq!(width.round(), 30.0);
    }

    #[test]
    fn a_label_in_a_row_wraps_at_70_characters() {
        let layout = Layout::left_to_right(Align::Min);
        let width = label_chars(&"a ".repeat(100), TextStyle::Body, 200.0, layout);
        assert_eq!(width.round(), 70.0);
    }

    #[test]
    fn a_heading_label_wraps_at_70_of_its_characters() {
        let layout = Layout::top_down(Align::Min);
        let width = label_chars(&"a ".repeat(100), TextStyle::Heading, 200.0, layout);
        assert_eq!(width.round(), 70.0);
    }

    #[test]
    fn a_label_in_a_sized_area_keeps_the_spaces_of_its_lines() {
        // Two words of 30 characters fill the first line, the third goes to the next.
        let text = ["0".repeat(30), "0".repeat(30), "0".repeat(30)].join(" ");
        let layout = Layout::centered_and_justified(Direction::TopDown);
        let width = label_chars(&text, TextStyle::Body, 200.0, layout);
        assert_eq!(width.round(), 61.0);
    }
}
