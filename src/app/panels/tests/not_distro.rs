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
use crate::app::panels::middle::settings::changelog::Changelog;
use crate::components::update::Release;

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
fn controls_of_the_update_settings_are_whole_in_the_smallest_window() {
    let app = app_on_settings(SubmenuGupax::Updates);
    assert_eq!(cut_controls(app, SMALLEST.x), [] as [&str; 0]);
}

#[test]
fn options_of_the_updates_change_their_own_setting() {
    let names = [
        "Notification for new updates",
        "Automatic updates",
        "Automatic restart",
    ];
    let settings = [
        "notification_update",
        "automatic_update",
        "automatic_restart",
    ];
    let app = || app_on_settings(SubmenuGupax::Updates);
    assert_eq!(settings_of(app, names), settings);
}

#[test]
fn first_start_question_lines_hold_70_characters_at_most() {
    assert_eq!(long_lines(first_start_question(LARGEST)), [] as [String; 0]);
}

fn release(version: &str, notes: &str) -> Release {
    Release {
        tag_name: version.to_owned(),
        prerelease: false,
        body: notes.to_owned(),
        published_at: Default::default(),
    }
}

fn app_with_changelog(notes: &str) -> App {
    let mut app = app_on_settings(SubmenuGupax::Updates);
    app.changelog_selected = Some(Changelog::new("gupax", &release("v2.0.1", notes)));
    app
}

#[test]
fn version_list_stands_between_the_buttons_that_use_it() {
    let spaces = [DEFAULT.x, SMALLEST.x].map(|width| {
        let mut app = app_on_settings(SubmenuGupax::Updates);
        let versions = release("pre-release-v4.16", "");
        let version = versions.tag_name.clone();
        app.update.lock().unwrap().gupax_versions.push(versions);
        *app.state
            .gupax
            .updates
            .selected_version_by_name_mut("gupax") = version;
        let screen = Screen::drawn(&mut app, vec2(width, LARGEST.y), draw_page);
        assert!(!screen.page_scrolls_sideways());
        // The buttons of Gupax, the first program.
        let [refresh, update] = ["Refresh", "Update"].map(|name| {
            let buttons = screen.named(&[name]).into_iter().map(|button| button.2);
            buttons.min_by(|a, b| a.top().total_cmp(&b.top())).unwrap()
        });
        let list = screen.of_role(Role::ComboBox)[0].2;
        let [first, second, third] = [refresh, list, update].map(|place| place.top().round());
        assert_eq!([second, third], [first; 2]);
        [list.left() - refresh.right(), update.left() - list.right()]
    });
    assert_eq!(spaces, [[8.0; 2]; 2]);
}

#[test]
fn changelog_lines_hold_70_characters_at_most() {
    let app = app_with_changelog(&"A long changelog paragraph. ".repeat(10));
    assert_eq!(tab_long_lines(app), [] as [String; 0]);
}

#[test]
fn boxes_of_the_binaries_have_the_same_width() {
    let mut app = app_on_settings(SubmenuGupax::Updates);
    app.binaries_version.xmrig_version = "v2.0.0-rc3".to_owned();
    let screen = Screen::drawn(&mut app, vec2(780.0, LARGEST.y), draw_page);
    let widths = crate::components::update::BINARIES_NAME.map(|name| {
        let name = screen.named(&[name])[0].2;
        let around = screen.frames.iter().filter(|f| f.contains_rect(name));
        around.map(|f| f.width()).fold(f32::INFINITY, f32::min)
    });
    assert_eq!(widths, [widths[0]; 5]);
}

#[test]
fn repository_fields_take_the_line_when_the_changelog_is_below() {
    let mut app = app_on_settings(SubmenuGupax::Updates);
    let screen = Screen::drawn(&mut app, vec2(SMALLEST.x, LARGEST.y), draw_page);
    let field = screen.of_role(Role::TextInput)[0].2;
    assert!(field.width() > SMALLEST.x / 2.0, "{field:?}");
}

fn changelog_below_the_binaries(width: f32) -> bool {
    let window = vec2(width, LARGEST.y);
    let screen = Screen::drawn(&mut app_with_changelog("Notes"), window, draw_page);
    let last_field = screen
        .of_role(Role::TextInput)
        .into_iter()
        .map(|w| w.2.bottom());
    let changelog = screen.named(&["Changelog"])[0].2.top();
    changelog > last_field.fold(0.0, f32::max)
}

#[test]
fn changelog_goes_below_the_binaries_where_it_has_less_than_half_of_a_line() {
    // At 730, half of the page is narrower than the version of a binary.
    let below = [SMALLEST.x, 730.0, DEFAULT.x].map(changelog_below_the_binaries);
    assert_eq!(below, [true, true, false]);
}

#[test]
fn changelog_below_the_binaries_shows_all_its_lines() {
    let notes: Vec<String> = (1..=40).map(|nr| format!("- change {nr}")).collect();
    let mut app = app_with_changelog(&notes.join("\n"));
    let screen = Screen::drawn(&mut app, vec2(SMALLEST.x, 4000.0), draw_page);
    // The page has the room for its whole height.
    assert_eq!(screen.scroll_bars(), 0);
    assert_eq!(
        screen
            .lines
            .iter()
            .filter(|line| line.starts_with("change"))
            .count(),
        40
    );
}

// The top of the text `shown` of the changelog, before and a second after the user picks a version
// in the list of the binary `name`. The changelog of that version was already open, and the page is
// scrolled by `scroll`.
fn changelog_tops_of_a_pick(window: Vec2, name: &str, scroll: f32, shown: &str) -> [f64; 2] {
    let ctx = context();
    let notes: Vec<String> = (1..=40).map(|nr| format!("- change {nr}")).collect();
    let notes = notes.join("\n");
    let mut app = app_with_changelog(&notes);
    let update = app.update.clone();
    let picked = release("v2.0.1", &notes);
    update.lock().unwrap().releases_by_name(name).push(picked);
    let mut draw = |ui: &mut Ui| draw_tab(&mut app, ui);
    let top = |page: &TreeUpdate| {
        let mut texts = page.nodes.iter();
        let text = texts.find(|(_, node)| node.value() == Some(shown));
        text.unwrap().1.bounds().unwrap().y0
    };
    let wheel = wheel_at(pos2(100.0, window.y / 2.0), -scroll);
    draw_frame(&ctx, window, wheel, &mut draw);
    let page = draw_later(&ctx, window, &mut draw);
    let before = top(&page);
    let mut lists = page
        .nodes
        .iter()
        .filter(|(_, node)| node.role() == Role::ComboBox);
    let list = click_node(lists.next().unwrap().0);
    draw_frame(&ctx, window, vec![list], &mut draw);
    let list = draw_frame(&ctx, window, vec![], &mut draw);
    let version = click_on(&list, "v2.0.1");
    draw_frame(&ctx, window, vec![version], &mut draw);
    [before, top(&draw_later(&ctx, window, draw))]
}

#[test]
fn changelog_of_a_version_picked_again_comes_into_view_in_a_window_of_the_smallest_width() {
    let window = vec2(SMALLEST.x, 800.0);
    let [_, top] = changelog_tops_of_a_pick(window, "gupax", 0.0, "Changelog");
    // The heading is high enough for its first lines to be in view.
    let middle = f64::from(window.y / 2.0);
    assert!((0.0..middle).contains(&top), "{top}");
}

#[test]
fn changelog_of_a_version_picked_at_the_end_of_the_page_comes_into_view() {
    let window = vec2(DEFAULT.x, 700.0);
    let [before, after] = changelog_tops_of_a_pick(window, "xmrig-proxy", 1000.0, "Changelog");
    assert!(before < 0.0, "{before}");
    assert!((0.0..window.y.into()).contains(&after), "{after}");
}

#[test]
fn first_lines_of_a_picked_changelog_come_into_view_beside_the_binaries() {
    let window = vec2(1100.0, 670.0);
    let [before, after] = changelog_tops_of_a_pick(window, "gupax", 0.0, "change 1");
    // The bottom bar takes three lines.
    let end = f64::from(window.y - 175.0);
    assert!(before > end && after < end - 60.0, "{before} {after}");
}

#[test]
fn update_options_take_one_line_below_the_update_button_on_a_1024x768_screen() {
    let mut app = app_on_settings(SubmenuGupax::Updates);
    let screen = Screen::drawn(&mut app, FIRST_ON_1024X768, draw_page);
    let options = [
        "Notification for new updates",
        "Automatic updates",
        "Automatic restart",
    ];
    assert_eq!(screen.lines_of(&options), 1);
}

#[test]
fn long_link_wraps_in_the_changelog() {
    let link = format!("https://github.com/{}", "a".repeat(80));
    let mut app = app_with_changelog(&format!("* a\n  * see {link}"));
    let screen = Screen::drawn(&mut app, DEFAULT, draw_page);
    let link = screen.widgets.iter().filter(|w| w.1.contains("aaa"));
    let end = link.map(|part| part.2.right()).fold(0.0, f32::max);
    // The margins of the page, and of the group of the changelog.
    assert!((1.0..DEFAULT.x - 8.0 - 7.0).contains(&end), "{end}");
}

#[test]
fn changelog_of_another_version_starts_at_its_first_line() {
    let notes: Vec<String> = (1..=100).map(|nr| format!("- change {nr}")).collect();
    let mut app = app_with_changelog(&notes.join("\n"));
    let ctx = context();
    let first_line = |app: &mut App, events| {
        draw_frame(&ctx, DEFAULT, events, |ui| draw_page(app, ui));
        let tree = draw_later(&ctx, DEFAULT, |ui| draw_page(app, ui));
        let mut nodes = tree.nodes.iter().map(|(_, node)| node);
        let line = nodes.find(|node| node.value() == Some("change 1"));
        line.unwrap().bounds().unwrap().y0
    };
    let start = first_line(&mut app, vec![]);
    let scrolled = first_line(&mut app, wheel_at(pos2(900.0, 700.0), -500.0));
    app.changelog_selected.as_mut().unwrap().version = "v2.0.0".to_owned();
    let other = first_line(&mut app, vec![]);
    first_line(&mut app, wheel_at(pos2(900.0, 700.0), -500.0));
    app.changelog_selected.as_mut().unwrap().binary = "p2pool".to_owned();
    let other_binary = first_line(&mut app, vec![]);
    assert!(scrolled < start);
    assert_eq!([other, other_binary], [start; 2]);
}

#[test]
fn wide_table_of_another_version_starts_at_its_first_column() {
    let cell = "a cell wider than the changelog ".repeat(5);
    let table = format!("| first | {cell} |\n| --- | --- |\n| 1 | 2 |\n");
    let mut app = app_with_changelog(&table);
    let ctx = context();
    let first_column = |app: &mut App, events| {
        draw_frame(&ctx, DEFAULT, events, |ui| draw_page(app, ui));
        let tree = draw_later(&ctx, DEFAULT, |ui| draw_page(app, ui));
        let mut nodes = tree.nodes.iter().map(|(_, node)| node);
        let column = nodes.find(|node| node.value() == Some("first"));
        column.unwrap().bounds().unwrap()
    };
    let start = first_column(&mut app, vec![]);
    let at = pos2(start.x0 as f32 + 5.0, start.y0 as f32 + 5.0);
    let mut sideways = wheel_at(at, 0.0);
    sideways[1] = egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: vec2(-300.0, 0.0),
        phase: egui::TouchPhase::Move,
        modifiers: Default::default(),
    };
    let scrolled = first_column(&mut app, sideways);
    app.changelog_selected.as_mut().unwrap().version = "v2.0.0".to_owned();
    let other = first_column(&mut app, vec![]);
    assert!(scrolled.x0 < start.x0);
    assert_eq!(other, start);
}

#[test]
fn tables_of_a_changelog_keep_their_own_columns() {
    let table = |cell: &str| format!("| {cell} | second |\n| --- | --- |\n| 1 | 2 |\n");
    let notes = format!(
        "{}\ntext\n\n{}",
        table("a long first cell of a table"),
        table("a")
    );
    let screen = Screen::drawn(&mut app_with_changelog(&notes), DEFAULT, draw_page);
    let second = screen.named(&["second"]);
    let lefts = second.iter().map(|column| column.2.left());
    let first = lefts.clone().fold(f32::INFINITY, f32::min);
    assert!(lefts.fold(0.0, f32::max) - first > 100.0);
    assert!(!screen.repaints);
}

#[test]
fn links_of_a_changelog_have_the_color_of_a_link() {
    let mut app = app_with_changelog("Notes in https://github.com/gupax-io/gupax");
    let link = text_color(&mut app, "https://github.com", draw_page);
    let text = text_color(&mut app, "Notes", draw_page);
    let dark = &crate::VISUALS_GUPAX_DARK;
    assert_eq!([link, text], [dark.hyperlink_color, dark.text_color()]);
}

#[test]
fn scroll_bar_of_a_changelog_stands_at_its_edge() {
    let notes: Vec<String> = (1..=100).map(|nr| format!("- change {nr}")).collect();
    let mut app = app_with_changelog(&notes.join("\n"));
    let screen = Screen::drawn(&mut app, DEFAULT, draw_page);
    let bars = screen.of_role(Role::ScrollBar).into_iter();
    // The bar of the page is in its margin.
    let bars = bars.map(|bar| bar.2.right()).filter(|end| *end < DEFAULT.x);
    let bar = bars.fold(0.0, f32::max);
    assert!(bar > DEFAULT.x - 30.0, "{bar}");
}

#[test]
fn page_stays_still_when_the_changelog_is_in_view() {
    let [before, after] = changelog_tops_of_a_pick(DEFAULT, "gupax", 0.0, "Changelog");
    assert_eq!(before, after);
}

#[test]
fn changelog_generated_by_github_fits_the_default_window() {
    let notes =
        "**Full Changelog**: https://github.com/gupax-io/gupax/compare/v2.0.0-rc2...v2.0.0-rc3";
    let notes = format!("{notes}\n\n{}", "A long paragraph. ".repeat(20));
    let screen = Screen::drawn(&mut app_with_changelog(&notes), DEFAULT, draw_page);
    assert!(!screen.page_scrolls_sideways());
    assert_eq!(long_lines(screen), [] as [String; 0]);
}

#[test]
fn changelog_text_after_a_wide_table_wraps_in_the_default_window() {
    let cell = "a cell wider than the changelog ".repeat(5);
    let table = format!("| {cell} | {cell} |\n| --- | --- |\n| 1 | 2 |\n");
    let notes = format!("{table}\n{}", "A long paragraph. ".repeat(20));
    let screen = Screen::drawn(&mut app_with_changelog(&notes), DEFAULT, draw_page);
    assert!(!screen.page_scrolls_sideways());
    let paragraph = screen
        .lines
        .iter()
        .filter(|line| line.contains("paragraph"));
    assert!(paragraph.map(|line| line.chars().count()).max().unwrap() <= 70);
}

#[test]
fn changelog_with_code_fits_the_smallest_window_at_scale_0_5() {
    let mut app = app_with_changelog("```\ncode\n```");
    let window = SMALLEST / 0.5;
    // A pixel is two points here, so the rounding of egui changes with the width.
    let scrolled = [0.0, 2.0, 4.0, 6.0, 8.0, 10.0].map(|more| {
        // The first frames measure the page in the points of scale 1.
        let window = vec2(window.x + more, window.y);
        let screen = Screen::drawn_over(6, &mut app, window, |app, ui| {
            ui.ctx().set_pixels_per_point(0.5);
            draw_page(app, ui);
        });
        screen.page_scrolls_sideways()
    });
    assert_eq!(scrolled, [false; 6]);
}

#[test]
fn changelog_is_centered_under_its_heading() {
    // A text of one word fills each line of the changelog.
    let text = "0".repeat(140);
    let screen = Screen::tab(&mut app_with_changelog(&text), LARGEST);
    let heading = screen.named(&["Changelog"])[0].2.center().x;
    let changelog = screen.named(&[&text])[0].2.center().x;
    assert!((heading - changelog).abs() < 1.0);
}
