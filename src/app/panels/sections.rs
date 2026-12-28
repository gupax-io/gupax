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

use egui::Button;
use egui::{
    Align, Color32, Frame, Id, Layout, Rect, Response, RichText, Slider, TextEdit, TextStyle, Ui,
    UiBuilder, WidgetText, vec2,
};

use crate::miscs::{DisabledHover, height_txt_before_button, width_txt};

/// Least width of a page for two columns of sections.
const MIN_TWO_COLUMNS_WIDTH: f32 = 1196.0;
const MAX_COLUMNS: usize = 2;
/// A narrower section puts each setting below its label. Columns side by side are wider.
const MIN_ROW_WIDTH: f32 = 580.0;
/// In a wider row, the width left stays empty.
pub const MAX_SETTING_WIDTH: f32 = 670.0;
/// Left and right margins of egui around the text of a field, together.
const TEXT_MARGINS_WIDTH: f32 = 8.0;
const LONGEST_END: &str = "255/255 ✔";

/// Two columns of sections side by side, or a single one when the page is narrow.
pub struct Columns(Vec<Column>);

struct Column {
    ui: Ui,
    // Drawn once the end of the section is known.
    last_border: Option<Border>,
}

struct Border {
    place: Rect,
    opacity: f32,
}

impl Border {
    fn draw(self, ui: &Ui) {
        let frame = Frame::group(ui.style());
        let mut painter = ui.painter().clone();
        painter.set_opacity(self.opacity);
        painter.add(frame.paint(self.place - frame.total_margin()));
    }
}

impl Columns {
    pub fn new(ui: &mut Ui) -> Self {
        let width = ui.available_width();
        let count = if width < MIN_TWO_COLUMNS_WIDTH {
            1
        } else {
            MAX_COLUMNS
        };
        let gap = ui.spacing().item_spacing.x;
        let width = ((width - gap * (count - 1) as f32) / count as f32).floor();
        let page = ui.available_rect_before_wrap();
        let columns = (0..count).map(|nr| {
            let left = page.left() + nr as f32 * (width + gap);
            // The last column takes what the rounding leaves.
            let right = if nr + 1 == count {
                page.right()
            } else {
                left + width
            };
            let place = page.with_min_x(left).with_max_x(right);
            let layout = Layout::top_down(Align::Min);
            let place = UiBuilder::new().id_salt(nr).max_rect(place).layout(layout);
            Column {
                ui: ui.new_child(place),
                last_border: None,
            }
        });
        Self(columns.collect())
    }

    /// Adds a section to the column `nr`, or to the last one when there are fewer.
    pub fn section<R>(
        &mut self,
        nr: usize,
        section: Section,
        content: impl FnOnce(&mut Ui) -> R,
    ) -> R {
        let nr = nr.min(self.0.len() - 1);
        let column = &mut self.0[nr];
        let (inner, border) = section.without_border(&mut column.ui, nr, content);
        if let Some(above) = column.last_border.replace(border) {
            above.draw(&column.ui);
        }
        inner
    }

    /// Ends the last sections of all columns together. The next ones begin on the same line.
    pub fn next_row(&mut self) {
        let borders = self
            .0
            .iter()
            .filter_map(|column| column.last_border.as_ref());
        // A section scrolled above the window has a negative place.
        let bottom = borders.map(|last| last.place.bottom());
        let bottom = bottom.fold(f32::NEG_INFINITY, f32::max);
        for column in &mut self.0 {
            if let Some(last) = column.last_border.take() {
                let place = last.place.with_max_y(bottom);
                Border { place, ..last }.draw(&column.ui);
                column.ui.advance_cursor_after_rect(place);
            }
        }
    }

    /// Puts what follows below the columns.
    pub fn end(mut self, ui: &mut Ui) {
        self.next_row();
        let columns = self.0.iter().map(|column| column.ui.min_rect());
        ui.advance_cursor_after_rect(columns.fold(Rect::NOTHING, Rect::union));
    }
}

/// A titled frame, as wide as its column.
#[derive(Clone, Copy, Default)]
pub struct Section<'a> {
    title: &'a str,
    help: &'a str,
    disabled: bool,
}

impl<'a> Section<'a> {
    pub fn new(title: &'a str) -> Self {
        Self {
            title,
            ..Self::default()
        }
    }

    /// The hover text of the title.
    pub fn help(self, help: &'a str) -> Self {
        Self { help, ..self }
    }

    pub fn enabled(self, enabled: bool) -> Self {
        let disabled = !enabled;
        Self { disabled, ..self }
    }

    pub fn show<R>(self, ui: &mut Ui, content: impl FnOnce(&mut Ui) -> R) -> R {
        let (inner, border) = self.without_border(ui, 0, content);
        border.draw(ui);
        inner
    }

    // The section is in the column `nr`. Returns its border too.
    fn without_border<R>(
        self,
        ui: &mut Ui,
        nr: usize,
        content: impl FnOnce(&mut Ui) -> R,
    ) -> (R, Border) {
        // A field keeps the focus when its section goes to another column.
        let id = Page::change(ui, |page| {
            page.column = nr;
            Id::new((page.id, self.title))
        });
        let mut frame = Frame::group(ui.style());
        frame.stroke.color = Color32::TRANSPARENT;
        let mut opacity = ui.opacity();
        let section = frame.show(ui, |ui| {
            if self.disabled {
                ui.disable();
                opacity = ui.opacity();
            }
            ui.set_width(ui.available_width());
            // Everything on a line is as tall as a field.
            let height = height_txt_before_button(ui, &TextStyle::Body);
            let spacing = ui.spacing_mut();
            spacing.interact_size.y = height;
            spacing.icon_width = height;
            spacing.icon_width_inner = height / 2.0;
            spacing.icon_spacing = spacing.item_spacing.x;
            ui.style_mut().drag_value_text_style = TextStyle::Body;
            let title = RichText::new(self.title).text_style(TextStyle::Button);
            let title = ui.label(title.strong());
            if !self.help.is_empty() {
                title.on_hover_text(self.help);
            }
            ui.add_space(ui.spacing().item_spacing.y);
            ui.scope_builder(UiBuilder::new().id(id), content).inner
        });
        let place = section.response.rect;
        (section.inner, Border { place, opacity })
    }
}

/// A text on the left of a place as high as a field.
pub fn cell(ui: &mut Ui, width: f32, text: impl Into<WidgetText>) -> Response {
    let size = vec2(width, height_txt_before_button(ui, &TextStyle::Body));
    let cell = ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui| {
        ui.set_min_width(width);
        ui.label(text)
    });
    cell.inner
}

// What the sections of the page being drawn have in common. A section as wide as the page counts in
// the first column.
#[derive(Clone, Copy, Default)]
struct Page {
    id: Option<Id>,
    column: usize,
    // The width of the longest label of each column in the last pass.
    longest: [f32; MAX_COLUMNS],
    // The same for the labels drawn so far in this pass.
    drawn: [f32; MAX_COLUMNS],
    // The label of the row being drawn.
    label: Option<Id>,
}

impl Page {
    fn change<R>(ui: &Ui, change: impl FnOnce(&mut Self) -> R) -> R {
        let id = Id::new("page with sections");
        ui.data_mut(|data| change(data.get_temp_mut_or_default(id)))
    }

    fn width_for(ui: &Ui, label: &str) -> f32 {
        let width = width_txt(ui, label, &TextStyle::Body).ceil();
        Self::change(ui, |page| {
            let drawn = &mut page.drawn[page.column];
            *drawn = drawn.max(width);
            page.longest[page.column].max(width)
        })
    }
}

/// Draws a page. The settings of each column start right after its longest label.
pub fn aligned_rows(ui: &mut Ui, content: impl FnOnce(&mut Ui)) {
    let id = ui.id().with("longest labels");
    let longest = ui.data(|data| data.get_temp(id)).unwrap_or_default();
    Page::change(ui, |page| {
        *page = Page {
            id: Some(ui.id()),
            longest,
            ..Page::default()
        }
    });
    content(ui);
    let drawn = Page::change(ui, |page| std::mem::take(page).drawn);
    if drawn != longest {
        ui.data_mut(|data| data.insert_temp(id, drawn));
        ui.ctx().request_discard("the longest labels changed");
    }
}

/// A line of a section: a label, then its setting.
pub fn row<R>(ui: &mut Ui, label: impl Into<RichText>, setting: impl FnOnce(&mut Ui) -> R) -> R {
    let most = MAX_SETTING_WIDTH + row_end(ui);
    wide_row(ui, label, |ui| {
        let mut place = ui.available_rect_before_wrap();
        place.set_width(place.width().min(most));
        ui.scope_builder(UiBuilder::new().max_rect(place), setting)
            .inner
    })
}

/// A [`row`] whose setting can take the width of the page.
pub fn wide_row<R>(
    ui: &mut Ui,
    label: impl Into<RichText>,
    setting: impl FnOnce(&mut Ui) -> R,
) -> R {
    let label: RichText = label.into();
    // The setting keeps the focus when it goes from the side of its label to below it.
    let id = ui.id().with(label.text());
    let setting = |ui: &mut Ui| ui.scope_builder(UiBuilder::new().id(id), setting).inner;
    if ui.available_width() < MIN_ROW_WIDTH {
        let label = (!label.is_empty()).then(|| ui.label(label).id);
        Page::change(ui, |page| page.label = label);
        return ui.horizontal(setting).inner;
    }
    let labels = Page::width_for(ui, label.text());
    let line = ui.horizontal(|ui| {
        let label = cell(ui, labels, label).id;
        Page::change(ui, |page| page.label = Some(label));
        setting(ui)
    });
    line.inner
}

/// Gives `setting` the label of its row as name for a screen reader.
pub fn named(ui: &Ui, setting: Response) -> Response {
    match Page::change(ui, |page| page.label) {
        Some(label) => setting.labelled_by(label),
        None => setting,
    }
}

/// Width kept at the end of a row for what follows its setting, with the space before it.
pub fn row_end(ui: &Ui) -> f32 {
    width_txt(ui, LONGEST_END, &TextStyle::Body) + ui.spacing().item_spacing.x
}

/// Width of the setting of a row, the same on every row of a column.
pub fn setting_width(ui: &Ui) -> f32 {
    (ui.available_width() - row_end(ui)).floor()
}

/// The area of a list, as wide as a setting and as tall as a field. `list` gets its width, and shows
/// `text` once closed.
pub fn list_area(ui: &mut Ui, text: &str, list: impl FnOnce(&mut Ui, f32) -> Response) {
    let size = vec2(setting_width(ui), ui.spacing().interact_size.y);
    // A list cuts a long text at the edge of its area.
    ui.allocate_ui(size, |ui| {
        fit_list_arrow(ui);
        let list = list(ui, size.x);
        let list = named(ui, list);
        let spacing = ui.spacing();
        let arrow = spacing.icon_width + spacing.icon_spacing + spacing.button_padding.x * 2.0;
        if width_txt(ui, text, &TextStyle::Body) > size.x - arrow {
            list.on_disabled_hover_text_in_view(text)
                .on_hover_text(text);
        }
    });
}

/// Makes the lists of `ui` as tall as a field.
pub fn fit_list_arrow(ui: &mut Ui) {
    ui.spacing_mut().icon_width = ui.text_style_height(&TextStyle::Body);
}

/// Width of each of `count` buttons that share the width of a setting.
pub fn button_share(ui: &Ui, count: usize) -> f32 {
    let gaps = ui.spacing().item_spacing.x * (count - 1) as f32;
    (setting_width(ui) - gaps) / count as f32
}

/// Buttons that select a value, with their text and hover text. The buttons of each line share the
/// width of a setting. Returns whether the user clicked one.
pub fn value_buttons<T: Clone + PartialEq>(
    ui: &mut Ui,
    selected: &mut T,
    lines: &[&[(T, &str, &str)]],
) -> bool {
    let mut clicked = false;
    ui.vertical(|ui| {
        for line in lines {
            let size = vec2(button_share(ui, line.len()), ui.spacing().interact_size.y);
            ui.horizontal(|ui| {
                for (value, text, help) in *line {
                    let button = Button::selectable(selected == value, *text).min_size(size);
                    let mut button = ui.add(button);
                    if !help.is_empty() {
                        button = button.on_hover_text(*help);
                    }
                    if button.clicked() {
                        *selected = value.clone();
                        clicked = true;
                    }
                }
            });
        }
    });
    clicked
}

/// A text field with the size of a setting.
pub fn text_edit(ui: &mut Ui, edit: TextEdit) -> Response {
    let size = [setting_width(ui), ui.spacing().interact_size.y];
    let edit = edit.vertical_align(Align::Center);
    let field = ui.add_sized(size, edit.desired_width(f32::INFINITY));
    named(ui, field)
}

/// Shows `help` when the pointer is on `field`, after the whole `text` if the field cuts it.
pub fn field_help(ui: &Ui, field: Response, text: &str, help: &str) -> Response {
    let room = field.rect.width() - TEXT_MARGINS_WIDTH;
    if width_txt(ui, text, &TextStyle::Body) <= room {
        return field.on_hover_text(help);
    }
    let field = field.on_disabled_hover_text_in_view(text);
    field.on_hover_ui(|ui| {
        ui.set_max_width(ui.spacing().tooltip_width);
        ui.label(text);
        ui.label(help);
    })
}

pub fn slider_row(ui: &mut Ui, label: &str, help: &str, slider: Slider) -> Response {
    row(ui, label, |ui| {
        ui.spacing_mut().slider_width = setting_width(ui);
        let slider = ui.add(slider).on_hover_text(help);
        named(ui, slider)
    })
}
