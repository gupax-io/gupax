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

use crate::app::Tab;
use crate::app::panels::lines::{button_lines, separator_width, width_button};
use egui::{Button, Panel, TextStyle};
use egui::{ScrollArea, Separator, Ui};
use log::debug;

const MAX_TAB_WIDTH: f32 = 300.0;

impl crate::app::App {
    pub fn top_panel(&mut self, ui: &mut egui::Ui) {
        debug!("App | Rendering TOP tabs");
        let tabs = Tab::from_show_processes(&self.state.gupax.show_processes);
        Panel::top("top").show_separator_line(true).show(ui, |ui| {
            // low spacing to fit more tabs on a line
            ui.style_mut().spacing.item_spacing.x = 4.0;
            ui.style_mut().spacing.button_padding.x = 4.0;
            // spacing of separator, will reduce width size of the button. Low value so that tabs can be selected easily.
            let spacing_separator = 2.0;
            ui.style_mut().override_text_style = Some(TextStyle::Heading);
            // height of tab menu relative to size of text. coeff 2.75 is arbitrary but good enough to be easily clickable.
            let height = ui
                .style()
                .text_styles
                .get(&TextStyle::Heading)
                .unwrap()
                .size
                * 2.75;
            let between = separator_width(ui, spacing_separator);
            let text = |tab: Tab| width_button(ui, &tab.to_string(), &TextStyle::Heading);
            let widest = tabs.iter().map(|tab| text(*tab)).fold(0.0, f32::max);
            let tabs: Vec<_> = tabs.into_iter().map(|tab| (widest, tab)).collect();
            let third = ui.ctx().viewport_rect().height() / 3.0;
            let space = ui.spacing().item_spacing.y;
            let line_height = height + spacing_separator * 2.0 + space;
            let mut width = ui.available_width();
            let mut lines = button_lines(tabs.clone(), width, between);
            // When the lines are higher than the area, a scroll bar takes some of its width.
            if line_height * lines.len() as f32 - space > third {
                width -= ui.spacing().scroll.allocated_width();
                lines = button_lines(tabs, width, between);
            }
            // Scroll to the selected tab when a key or a smaller window put it out of view.
            let last = egui::Id::new("last tab");
            let shown = (self.tab, width as u32, third as u32);
            let scrolls = ui.data(|data| data.get_temp(last)) != Some(shown);
            ui.data_mut(|data| data.insert_temp(last, shown));
            let count = lines[0].len() as f32;
            let tab_width = lines[0][0].0.min(MAX_TAB_WIDTH);
            let line_width = count * (tab_width + between) - between;
            let side = ((width - line_width) / 2.0).max(0.0);
            let area = ScrollArea::vertical().max_height(third);
            area.min_scrolled_height(third).show(ui, |ui| {
                for line in lines {
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Min), |ui| {
                        // Tabs with their maximum width stay in the middle.
                        ui.add_space(side);
                        let size = [tab_width, height];
                        let line = line.into_iter().map(|(_, tab)| tab);
                        self.tabs(ui, size, spacing_separator, line, scrolls)
                    });
                }
            });
        });
    }

    // One line of tabs. It `scrolls` to the selected one.
    fn tabs(
        &mut self,
        ui: &mut Ui,
        size: [f32; 2],
        spacing_separator: f32,
        tabs: impl ExactSizeIterator<Item = Tab>,
        scrolls: bool,
    ) {
        let nb_tabs = tabs.len();
        for (count, tab) in tabs.enumerate() {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    // we don't want y item spacing to influence the added space
                    ui.style_mut().spacing.item_spacing.y = 0.0;
                    ui.add_space(spacing_separator);
                    ui.horizontal(|ui| {
                        let selected = Button::selectable(self.tab == tab, tab.to_string());
                        let button = ui.add_sized(size, selected);
                        if scrolls && self.tab == tab {
                            let at_once = egui::style::ScrollAnimation::none();
                            button.scroll_to_me_animation(None, at_once);
                        }
                        if button.clicked() {
                            self.tab = tab
                        }
                    });
                    // add a space to prevent selectable button to be at the same line as the end of the top bar. Make it the same spacing as separators.
                    ui.add_space(spacing_separator);
                });
                if count + 1 != nb_tabs {
                    ui.add(Separator::default().spacing(spacing_separator).vertical());
                }
            });
        }
    }
}
