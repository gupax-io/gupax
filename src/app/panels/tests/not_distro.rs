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

use super::*;

fn first_start_question(size: Vec2) -> Screen {
    let mut app = app();
    app.ask_download_binaries();
    Screen::question(&mut app, size)
}

#[test]
fn first_start_question_keeps_its_two_buttons_on_a_1366x768_screen() {
    first_start_question(MAXIMIZED_1366X768).assert_buttons(2);
}

#[test]
fn first_start_question_keeps_its_two_buttons_in_the_smallest_window() {
    first_start_question(SMALLEST).assert_buttons(2);
}

#[test]
fn first_start_question_keeps_its_two_buttons_in_the_default_window() {
    first_start_question(DEFAULT).assert_buttons(2);
}

#[test]
fn first_start_question_lines_hold_70_characters_at_most() {
    assert_eq!(long_lines(first_start_question(LARGEST)), [] as [String; 0]);
}
