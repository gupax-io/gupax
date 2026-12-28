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

pub mod bottom;
pub mod lines;
pub mod middle;
pub mod quit_error;
pub mod sections;
#[cfg(test)]
pub mod tests;
pub mod top;

use crate::miscs::line_width;
use egui::style::ScrollStyle;
use egui::{Frame, Id, Margin, Panel, PanelState, Rect, Ui, UiBuilder, Vec2};
use sections::aligned_rows;

/// The central panel. Each `page` keeps its own scroll position.
fn page_panel(ui: &mut Ui, page: impl egui::AsIdSalt, content: impl FnOnce(&mut Ui)) {
    fit_hover_texts(ui);
    let frame = Frame::central_panel(ui.style());
    let margin = frame.inner_margin;
    let page = |ui: &mut Ui| {
        ui.push_id(page, |ui| {
            scrolled(ui, margin, |ui| aligned_rows(ui, content))
        })
    };
    let panel = egui::CentralPanel::default().frame(frame.inner_margin(0.0));
    panel.show(ui, page);
}

// egui places a bottom panel with its height of the last pass. A new height needs another pass.
fn bottom_panel(ui: &mut Ui, id: Id, separator_line: bool, content: impl FnOnce(&mut Ui)) {
    let height = |ui: &Ui| PanelState::load(ui.ctx(), id).map(|panel| panel.outer_rect.height());
    let last = height(ui);
    let panel = Panel::bottom(id).show_separator_line(separator_line);
    panel.show(ui, content);
    if height(ui) != last {
        ui.ctx().request_discard("height of a bottom panel");
    }
}

// Shows a scroll bar in each direction where `content` is too large. The bars are drawn in the
// `margin`, so the content keeps its size when they come and go.
fn scrolled(ui: &mut Ui, margin: Margin, content: impl FnOnce(&mut Ui)) {
    let style = ui.spacing().scroll;
    ui.spacing_mut().scroll = floating_bars(style, f32::from(margin.right), 0.0);
    // egui rounds sizes, so content as large as the page can be slightly larger than it. This part
    // of the margin absorbs the difference.
    let rounding = 1.0 + 1.0 / ui.pixels_per_point();
    let taken = (rounding.ceil() as i8).min(margin.right);
    let margin = Margin {
        right: margin.right - taken,
        bottom: margin.bottom - taken,
        ..margin
    };
    let area = egui::ScrollArea::both().auto_shrink(false);
    // egui gives a scroll area a minimum height, which can be more than the panel has.
    let area = area.min_scrolled_height(0.0).content_margin(margin);
    area.show(ui, |ui| {
        ui.spacing_mut().scroll = style;
        // The content gets the size of the visible part. It can be longer than that.
        let size = (ui.available_size() - Vec2::splat(taken.into())).max(Vec2::ZERO);
        let view = Rect::from_min_size(ui.cursor().min, size);
        ui.scope_builder(UiBuilder::new().max_rect(view), content);
    });
}

// Hover texts wrap at [`crate::TEXT_LINE_CHARS`] characters, or at the edge of a narrower window.
fn fit_hover_texts(ui: &Ui) {
    let ctx = ui.ctx();
    let margin = Frame::popup(ui.style()).total_margin().sum().x;
    let width = line_width(ui).min(ctx.content_rect().width() - margin);
    if ctx.global_style().spacing.tooltip_width != width {
        ctx.all_styles_mut(|style| style.spacing.tooltip_width = width);
    }
}

/// Floating scroll bars of `width` with the look of the `solid` ones. They take `room` from the
/// content. egui keeps a floating bar in view when the end of its area is hidden, and hides a
/// solid one.
fn floating_bars(solid: ScrollStyle, width: f32, room: f32) -> ScrollStyle {
    ScrollStyle {
        foreground_color: solid.foreground_color,
        bar_width: width,
        floating_width: width,
        floating_allocated_width: room,
        interact_background_opacity: 1.0,
        interact_handle_opacity: 1.0,
        ..ScrollStyle::thin()
    }
}
