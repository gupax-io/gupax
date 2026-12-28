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

pub fn width_button(ui: &Ui, text: &str, style: &TextStyle) -> f32 {
    width_txt(ui, text, style) + ui.spacing().button_padding.x * 2.0
}

#[cfg(test)]
mod tests {
    use super::button_lines;

    // The lines of buttons whose texts have the widths `natural`, 10 points apart. Each button
    // is its number.
    fn lines(natural: &[f32], available: f32) -> Vec<Vec<(f32, usize)>> {
        let buttons = natural.iter().copied().zip(1..).collect();
        button_lines(buttons, available, 10.0)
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
