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

use crate::miscs::width_txt;
use egui::{Hyperlink, Image, Label, Separator, TextStyle, TextWrapMode, Ui};

use crate::SPACE;
// prevent compiling if no elements are added to a header. No need for a header then.
const fn check_header_element(is_logo_none: bool, is_links_empty: bool, is_subtitle_none: bool) {
    if is_logo_none && is_links_empty && is_subtitle_none {
        panic!("header_tab must be used with at least one element");
    }
}
/// logo first, first hyperlink will be the header, description under.
/// will take care of centering widgets if boerder weight is more than 0.
#[allow(clippy::needless_range_loop)]
pub fn header_tab(
    ui: &mut Ui,
    logo: Option<Image>,
    // text, link, hover text
    links: &[(&str, &str, &str)],
    subtitle: Option<&str>,
    one_line_center: bool,
) {
    check_header_element(logo.is_none(), links.is_empty(), subtitle.is_none());
    ui.add_space(SPACE);
    ui.scope(|ui| {
        ui.style_mut().wrap_mode = Some(TextWrapMode::Extend);
        ui.style_mut().override_text_style = Some(TextStyle::Heading);
        ui.spacing_mut().item_spacing.x = 0.0;
        if one_line_center {
            let height_logo = 64.0;
            let width_links: Vec<f32> = links
                .iter()
                .map(|x| width_txt(ui, x.0, &TextStyle::Heading))
                .collect();
            let nb_txt = links.len() + if subtitle.is_some() { 1 } else { 0 };
            // width of separator depends of width of ui and number of texts
            let width_separator =
                (ui.available_width() / ui.text_style_height(&TextStyle::Heading) * 4.0)
                    / nb_txt as f32;
            let width_logo = if logo.is_some() {
                height_logo + width_separator
            } else {
                0.0
            };
            let mut width_line = width_logo
                + width_links.iter().sum::<f32>()
                + (links.len() as f32 - 1.0) * width_separator;
            let width_subtitle = subtitle.map_or(0.0, |subtitle| {
                width_separator + width_txt(ui, subtitle, &TextStyle::Body)
            });
            // On a narrow page, the subtitle goes under the links.
            let fits = width_line + width_subtitle <= ui.available_width();
            let (subtitle, under) = if fits {
                width_line += width_subtitle;
                (subtitle, None)
            } else {
                (None, subtitle)
            };
            let border_width = ((ui.available_width() - width_line) / 2.0).max(0.0);
            ui.horizontal(|ui| {
                ui.add_space(border_width);
                if let Some(logo) = logo {
                    ui.add_sized([height_logo, height_logo], logo);
                    ui.add_sized(
                        [0.0, height_logo],
                        Separator::default().vertical().spacing(width_separator),
                    );
                }
                for (count, link) in links.iter().enumerate() {
                    ui.add_sized(
                        [width_links[count], height_logo],
                        // [0.0, height_logo],
                        Hyperlink::from_label_and_url(link.0, link.1),
                    );
                    if count != (links.len() - 1) || subtitle.is_some() {
                        ui.add_sized(
                            [0.0, height_logo],
                            Separator::default().vertical().spacing(width_separator),
                        );
                    }
                }
                if let Some(desc) = subtitle {
                    ui.style_mut().override_text_style = Some(TextStyle::Body);
                    ui.add_sized([0.0, height_logo], Label::new(desc));
                }
            });
            if let Some(desc) = under {
                ui.style_mut().override_text_style = Some(TextStyle::Body);
                ui.style_mut().wrap_mode = Some(TextWrapMode::Wrap);
                ui.vertical_centered(|ui| ui.label(desc));
            }
        } else {
            // top down
            ui.vertical_centered(|ui| {
                if let Some(source) = logo {
                    ui.add(source);
                }
                for link in links {
                    ui.hyperlink_to(link.0, link.1);
                }
                if let Some(desc) = subtitle {
                    ui.style_mut().override_text_style = Some(TextStyle::Body);
                    ui.label(desc);
                }
            });
        }
    });
    ui.add_space(SPACE);
}
