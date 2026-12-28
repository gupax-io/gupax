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

use std::borrow::Cow;

use egui::{Align, Layout, vec2};
use egui::{Button, Checkbox, Response, Separator, TextStyle, Ui};

use crate::miscs::{height_txt_before_button, width_txt};

const SEPARATOR: f32 = 6.0;

/// Splits `buttons` into as few lines as possible, `between` apart.
///
/// Each button comes with the width of its text, and is returned with the width to draw it in.
/// Every line but the last has the same number of buttons. All buttons have the same width, except
/// on a line where a text is wider than that.
pub fn button_lines<T>(buttons: Vec<(f32, T)>, available: f32, between: f32) -> Vec<Vec<(f32, T)>> {
    let natural: Vec<f32> = buttons.iter().map(|button| button.0).collect();
    let needed = |line: &[f32]| line.iter().map(|w| w + between).sum::<f32>() - between;
    let count = natural.len();
    let per_line = (1..=count)
        .map(|lines| count.div_ceil(lines))
        .find(|per_line| natural.chunks(*per_line).all(|l| needed(l) <= available))
        .unwrap_or(1);
    let share = (available + between) / per_line as f32 - between;
    let mut buttons = buttons.into_iter().map(|button| button.1);
    let line = |line: &[f32]| {
        let spare = ((available - needed(line)) / line.len() as f32).max(0.0);
        let even = line.iter().all(|w| *w <= share);
        let width = |w: &f32| if even { share } else { w + spare };
        line.iter().map(width).zip(buttons.by_ref()).collect()
    };
    natural.chunks(per_line).map(line).collect()
}

/// Width of a separator of `size` and of the space on both of its sides.
pub fn separator_width(ui: &Ui, size: f32) -> f32 {
    ui.spacing().item_spacing.x * 2.0 + size
}

/// Draws `items` on as few lines as possible. Each item comes with the width it needs, and `add`
/// gets the width to draw it in.
pub fn item_lines<T>(ui: &mut Ui, items: Vec<(f32, T)>, add: impl FnMut(&mut Ui, f32, T)) {
    lines(ui, items, false, add);
}

fn lines<T>(
    ui: &mut Ui,
    items: Vec<(f32, T)>,
    separated: bool,
    mut add: impl FnMut(&mut Ui, f32, T),
) {
    let spacing = ui.spacing().item_spacing.x;
    let between = if separated {
        separator_width(ui, SEPARATOR)
    } else {
        spacing
    };
    ui.vertical(|ui| {
        for line in button_lines(items, ui.available_width(), between) {
            ui.horizontal(|ui| {
                for (nr, (width, item)) in line.into_iter().enumerate() {
                    if separated && nr > 0 {
                        ui.add(Separator::default().spacing(SEPARATOR));
                    }
                    add(ui, width, item);
                }
            });
        }
    });
}

/// Starts a new line when less than `width` is left on this one. Returns whether it did.
pub fn next_block(ui: &mut Ui, width: f32) -> bool {
    let moves = ui.available_size_before_wrap().x < width;
    if moves {
        new_line(ui);
    }
    moves
}

pub fn new_line(ui: &mut Ui) {
    ui.end_row();
    // egui places a block too high on a line that starts below the end of the `Ui`.
    ui.expand_to_include_y(ui.cursor().top());
}

/// [`next_block`], with a separator before a block that stays on the line.
pub fn next_separated_block(ui: &mut Ui, width: f32) {
    let separator = ui.spacing().item_spacing.x + SEPARATOR;
    if !next_block(ui, separator + width) {
        ui.add(Separator::default().spacing(SEPARATOR));
    }
}

pub fn group_margin(ui: &Ui) -> f32 {
    egui::Frame::group(ui.style()).total_margin().sum().x
}

/// Width needed beside the rail of a slider, for a number as long as `number` and its `unit`.
pub fn width_beside_slider(ui: &Ui, number: &str, unit: &str) -> f32 {
    let spacing = ui.spacing().item_spacing.x;
    let number = width_button(ui, number, &TextStyle::Button);
    let number = number.max(ui.spacing().interact_size.x) + spacing;
    let unit = match unit {
        "" => 0.0,
        unit => width_txt(ui, unit, &TextStyle::Body) + spacing,
    };
    number + unit
}

pub fn width_button(ui: &Ui, text: &str, style: &TextStyle) -> f32 {
    width_txt(ui, text, style) + ui.spacing().button_padding.x * 2.0
}

pub fn width_checkbox(ui: &Ui, text: &str, style: &TextStyle) -> f32 {
    let icon = ui.spacing().icon_width + ui.spacing().icon_spacing;
    icon + width_txt(ui, text, style)
}

/// A button: whether it is selected (`None` if it cannot be), its text and its help.
pub type Choice<'a> = (Option<bool>, Cow<'a, str>, &'a str);

/// Width of `values` on one line of [`value_lines`].
pub fn values_width<T: ToString>(ui: &Ui, values: &[T], least: f32) -> f32 {
    let width = |value: &T| choice_width(ui, &value.to_string(), least);
    separated_width(ui, values.iter().map(width))
}

fn separated_width(ui: &Ui, widths: impl ExactSizeIterator<Item = f32>) -> f32 {
    let gaps = separated_gaps(ui, widths.len() - 1);
    widths.sum::<f32>() + gaps
}

/// Width of `count` separators of a line of blocks, with the space around them.
pub fn separated_gaps(ui: &Ui, count: usize) -> f32 {
    separator_width(ui, SEPARATOR) * count as f32
}

fn choice_width(ui: &Ui, text: &str, least: f32) -> f32 {
    width_button(ui, text, &text_style(ui)).max(least)
}

/// [`choice_lines`] that select one of `values`.
pub fn value_lines<T: Copy + PartialEq + ToString>(
    ui: &mut Ui,
    selected: &mut T,
    values: &[T],
    help: impl Fn(&T) -> &str,
    least: f32,
) {
    let choices = values.iter().map(|value| {
        let is_selected = Some(selected == value);
        (is_selected, value.to_string().into(), help(value))
    });
    let choices = choices.collect();
    if let Some(nr) = choice_lines(ui, choices, least) {
        *selected = values[nr];
    }
}

/// Draws buttons on as few lines as possible, with separators between them. Each is at least
/// `least` wide. Returns the number of the one clicked.
pub fn choice_lines(ui: &mut Ui, choices: Vec<Choice>, least: f32) -> Option<usize> {
    let height = height_txt_before_button(ui, &TextStyle::Button);
    let width = |choice: &Choice| choice_width(ui, &choice.1, least);
    let choices = choices.into_iter().map(|c| (width(&c), c)).collect();
    clickable_lines(ui, choices, |ui, width, (selected, text, help)| {
        let button = match selected {
            Some(selected) => Button::selectable(selected, text),
            None => Button::new(text),
        };
        ui.add_sized([width, height], button).on_hover_text(help)
    })
}

/// The value, the text and the help of a checkbox.
pub type Checkable<'a> = (&'a mut bool, Cow<'a, str>, Option<&'a str>);

/// Width of checkboxes of `texts` on one line of [`checkbox_lines`].
#[cfg(not(feature = "distro"))]
pub fn checkboxes_width(ui: &Ui, texts: &[&str]) -> f32 {
    let style = text_style(ui);
    let width = |text: &&str| width_checkbox(ui, text, &style);
    separated_width(ui, texts.iter().map(width))
}

/// [`column_lines`] of checkboxes.
pub fn checkbox_lines(ui: &mut Ui, checkboxes: Vec<Checkable>) -> Option<usize> {
    let style = text_style(ui);
    let width = |checkbox: &Checkable| width_checkbox(ui, &checkbox.1, &style);
    let checkboxes = checkboxes.into_iter().map(|c| (width(&c), c)).collect();
    column_lines(ui, checkboxes, |ui, (checked, text, help)| {
        let checkbox = ui.add(Checkbox::new(checked, text));
        match help {
            Some(help) => checkbox.on_hover_text(help),
            None => checkbox,
        }
    })
}

/// Draws checkboxes or radio buttons on as few lines as possible, with separators between them.
/// They line up in columns. Each comes with its width. Returns the number of the one clicked.
pub fn column_lines<T>(
    ui: &mut Ui,
    items: Vec<(f32, T)>,
    mut add: impl FnMut(&mut Ui, T) -> Response,
) -> Option<usize> {
    let height = ui.spacing().icon_width * 1.5;
    let natural: Vec<f32> = items.iter().map(|item| item.0).collect();
    let between = separator_width(ui, SEPARATOR);
    let available = ui.available_size_before_wrap().x;
    let columns = columns(&natural, available, between);
    let gaps = between * (columns.len() - 1) as f32;
    let spare = available - columns.iter().sum::<f32>() - gaps;
    let spare = (spare / columns.len() as f32).max(0.0);
    let from_the_left = Layout::left_to_right(Align::Center).with_main_align(Align::Min);
    let from_the_left = from_the_left.with_main_justify(true);
    let mut clicked = None;
    let mut items = items.into_iter().enumerate().peekable();
    ui.vertical(|ui| {
        while items.peek().is_some() {
            ui.horizontal(|ui| {
                for (column, (nr, (_, item))) in columns.iter().zip(items.by_ref()) {
                    if nr % columns.len() > 0 {
                        ui.add(Separator::default().spacing(SEPARATOR));
                    }
                    let cell = vec2(column + spare, height);
                    let item = ui.allocate_ui_with_layout(cell, from_the_left, |ui| add(ui, item));
                    if item.inner.clicked() {
                        clicked = Some(nr);
                    }
                }
            });
        }
    });
    clicked
}

// The width of each column for items of the widths `natural`, `between` apart. There are as few
// lines as possible, with the same number of items on each but the last.
fn columns(natural: &[f32], available: f32, between: f32) -> Vec<f32> {
    let count = natural.len().max(1);
    let widths = |per_line: usize| -> Vec<f32> {
        let items = |nr| natural.iter().skip(nr).step_by(per_line).copied();
        let widest = |nr| items(nr).fold(0.0, f32::max);
        (0..per_line).map(widest).collect()
    };
    let needed = |columns: &[f32]| columns.iter().map(|w| w + between).sum::<f32>() - between;
    let columns = (1..=count).map(|lines| widths(count.div_ceil(lines)));
    let mut fitting = columns.filter(|c| c.len() == 1 || needed(c) <= available);
    fitting.next().unwrap_or_default()
}

// The style of the texts of buttons and checkboxes.
fn text_style(ui: &Ui) -> TextStyle {
    let style = ui.style().override_text_style.clone();
    style.unwrap_or(TextStyle::Button)
}

fn clickable_lines<T>(
    ui: &mut Ui,
    items: Vec<(f32, T)>,
    mut add: impl FnMut(&mut Ui, f32, T) -> Response,
) -> Option<usize> {
    let items = items.into_iter().enumerate();
    let items = items.map(|(nr, (width, item))| (width, (nr, item)));
    let mut clicked = None;
    lines(ui, items.collect(), true, |ui, width, (nr, item)| {
        if add(ui, width, item).clicked() {
            clicked = Some(nr);
        }
    });
    clicked
}

#[cfg(test)]
mod tests {
    use super::button_lines;
    use super::columns;

    // The lines of buttons whose texts have the widths `natural`, 10 points apart. Each button
    // is its number.
    fn lines(natural: &[f32], available: f32) -> Vec<Vec<(f32, usize)>> {
        let buttons = natural.iter().copied().zip(1..).collect();
        button_lines(buttons, available, 10.0)
    }

    #[test]
    fn columns_are_as_wide_as_their_widest_item() {
        let natural = [50.0, 20.0, 30.0, 40.0];
        assert_eq!(columns(&natural, 200.0, 10.0), natural);
        assert_eq!(columns(&natural, 100.0, 10.0), [50.0, 40.0]);
    }

    #[test]
    fn items_wider_than_the_line_take_one_column() {
        assert_eq!(columns(&[50.0, 80.0], 60.0, 10.0), [80.0]);
    }

    #[test]
    fn buttons_that_fit_share_one_line_evenly() {
        assert_eq!(lines(&[50.0, 80.0], 200.0), [[(95.0, 1), (95.0, 2)]]);
    }

    #[test]
    fn a_text_wider_than_its_share_keeps_its_width() {
        assert_eq!(lines(&[20.0, 100.0], 160.0), [[(35.0, 1), (115.0, 2)]]);
    }

    #[test]
    fn buttons_too_wide_for_one_line_are_spread_evenly_over_two() {
        let two = [[(70.0, 1), (70.0, 2)], [(70.0, 3), (70.0, 4)]];
        assert_eq!(lines(&[50.0, 50.0, 50.0, 50.0], 150.0), two);
    }

    #[test]
    fn buttons_fit_a_line_without_a_separator_after_the_last() {
        assert_eq!(lines(&[95.0, 95.0], 200.0), [[(95.0, 1), (95.0, 2)]]);
    }

    #[test]
    fn a_shorter_last_line_keeps_the_width_of_the_buttons_above() {
        let two = [vec![(70.0, 1), (70.0, 2)], vec![(70.0, 3)]];
        assert_eq!(lines(&[50.0, 50.0, 50.0], 150.0), two);
    }
}
