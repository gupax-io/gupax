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

use crate::app::App;
use crate::app::Tab;
use crate::app::click_node;
use crate::app::click_on;
use crate::app::eframe_impl::ProcessStatesGui;
use crate::app::keys::KeyPressed;
use crate::app::node_event;
use crate::app::panels::middle::common::list_poolnode::PoolNode;
use crate::app::submenu_enum::{SubmenuGupax, SubmenuP2pool, SubmenuStatus};
use crate::components::gupax::Ratio;
use crate::components::node::RemoteNode;
use crate::disk::node::Node;
use crate::disk::state::{AutoStart, GupaxTheme, Notification};
use crate::helper::ProcessName;
use crate::helper::ProcessSignal;
use crate::helper::ProcessState;
use crate::helper::xvb::algorithm::{ManualDonationLevel, ManualDonationMetric};
use crate::helper::xvb::algorithm::{XvbMode, XvbModeChoice};
use crate::inits::{init_passes, init_text_styles};
use crate::utils::errors::{ErrorButtons, ErrorFerris};
use crate::{APP_MAX_HEIGHT, APP_MAX_SCALE, APP_MAX_WIDTH};
use egui::Pos2;
use egui::accesskit::{Action, Role, TreeUpdate};
use egui::{Context, RawInput, Rect, Shape, Ui, Vec2, pos2, vec2};
use std::time::Instant;

#[cfg(not(feature = "distro"))]
mod not_distro;

pub const SMALLEST: Vec2 = vec2(crate::APP_MIN_WIDTH, crate::APP_MIN_HEIGHT);
pub const DEFAULT: Vec2 = vec2(crate::APP_DEFAULT_WIDTH, crate::APP_DEFAULT_HEIGHT);
// The title bar and a desktop panel take 70 points of the screen.
const MAXIMIZED_1366X768: Vec2 = vec2(1366.0, 698.0);

// The role, the text and the place of a widget.
type Widget = (Role, String, Rect);

struct Screen {
    window: Rect,
    // Space the panels took. The part past the window is out of reach.
    taken: Rect,
    widgets: Vec<Widget>,
    // Vertical lines, the separators of the bars.
    separators: Vec<[Pos2; 2]>,
    // Rectangles with a border.
    frames: Vec<Rect>,
    // Rectangles painted with a visible color.
    fills: Vec<Rect>,
    // Lines of the texts that the user cannot edit.
    lines: Vec<String>,
    disabled: Vec<String>,
    // Passes of the last frame.
    passes: usize,
    // The last frame asks for another one at once.
    repaints: bool,
}

// The context of the screen tests, set up as the app sets up its own.
pub fn context() -> Context {
    let ctx = Context::default();
    ctx.enable_accesskit();
    egui_extras::install_image_loaders(&ctx);
    init_passes(&ctx);
    init_text_styles(&ctx, 1.0);
    // Sizes settle at once: animations take no time.
    ctx.all_styles_mut(|style| style.animation_time = 0.0);
    // Hinting takes time to sharpen the letters, and keeps the layout the same.
    ctx.all_styles_mut(|style| style.visuals.text_options.font_hinting = false);
    ctx.options_mut(|options| options.warn_on_id_clash = true);
    ctx
}

// The number of the frame being drawn, from 1.
fn frame(ui: &Ui) -> usize {
    ui.ctx().cumulative_frame_nr() as usize + 1
}

fn key_pass(ui: &Ui) -> bool {
    frame(ui) == 3 && ui.ctx().current_pass_index() == 0
}

fn key_in(ui: &Ui, key: &KeyPressed) -> KeyPressed {
    if key_pass(ui) {
        key.clone()
    } else {
        KeyPressed::None
    }
}

fn draw_question(app: &mut App, ui: &mut Ui) {
    let states = ProcessStatesGui::new(app);
    app.quit_error_panel(ui, &states, &KeyPressed::None);
}

fn draw_page(app: &mut App, ui: &mut Ui) {
    let states = ProcessStatesGui::new(app);
    app.middle_panel(ui, KeyPressed::None, &states);
}

// The page between the top and bottom bars.
fn draw_tab(app: &mut App, ui: &mut Ui) {
    let states = ProcessStatesGui::new(app);
    app.top_panel(ui);
    app.bottom_panel(ui, &KeyPressed::None, false, &states);
    app.middle_panel(ui, KeyPressed::None, &states);
}

fn draw_question_or_tab(app: &mut App, ui: &mut Ui, key: &KeyPressed) {
    if !app.error_state.error {
        return draw_tab(app, ui);
    }
    let states = ProcessStatesGui::new(app);
    app.quit_error_panel(ui, &states, key);
}

fn draw_frame(
    ctx: &Context,
    size: Vec2,
    events: Vec<egui::Event>,
    panels: impl FnMut(&mut Ui),
) -> TreeUpdate {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
        events,
        ..Default::default()
    };
    draw_input(ctx, input, panels)
}

fn draw_input(ctx: &Context, input: RawInput, panels: impl FnMut(&mut Ui)) -> TreeUpdate {
    let mut output = ctx.run_ui(input, panels);
    let tree = output.platform_output.accesskit_update.take().unwrap();
    output.drop_without_applying_deltas();
    tree
}

// The frame of a window of `size` that comes a second after the last one.
fn draw_later(ctx: &Context, size: Vec2, mut panels: impl FnMut(&mut Ui)) -> TreeUpdate {
    let mut quarter = || {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
            time: Some(ctx.input(|input| input.time) + 0.25),
            ..Default::default()
        };
        draw_input(ctx, input, &mut panels)
    };
    (0..3).for_each(|_| drop(quarter()));
    quarter()
}

// The lowest edge of what `tree` shows.
fn end_of(tree: &TreeUpdate) -> f64 {
    let bounds = tree.nodes.iter().filter_map(|(_, node)| node.bounds());
    bounds.map(|bounds| bounds.y1).fold(0.0, f64::max)
}

fn wheel_at(at: Pos2, delta: f32) -> Vec<egui::Event> {
    let wheel = egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: vec2(0.0, delta),
        phase: egui::TouchPhase::Move,
        modifiers: Default::default(),
    };
    vec![egui::Event::PointerMoved(at), wheel]
}

// The frame where the button `name` of `panels` is clicked, in the default window.
fn click(app: &mut App, name: &str, mut panels: impl FnMut(&mut App, &mut Ui)) -> TreeUpdate {
    let ctx = context();
    let tree = draw_frame(&ctx, DEFAULT, vec![], |ui| panels(app, ui));
    let click = click_on(&tree, name);
    draw_frame(&ctx, DEFAULT, vec![click], |ui| panels(app, ui))
}

fn drag(app: &mut App, from: Pos2, by: Vec2, mut panels: impl FnMut(&mut App, &mut Ui)) {
    let ctx = context();
    let mut draw = |time, event| {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), DEFAULT)),
            // egui computes the speed of the pointer.
            time: Some(time),
            events: vec![event],
            ..Default::default()
        };
        let output = ctx.run_ui(input, |ui| panels(app, ui));
        output.drop_without_applying_deltas();
    };
    let press = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    draw(1.0, egui::Event::PointerMoved(from));
    draw(2.0, press(from, true));
    draw(3.0, egui::Event::PointerMoved(from + by));
    draw(4.0, press(from + by, false));
}

// The texts that `panels` show while the pointer rests at `at`, except the ones in text fields.
fn texts_with_pointer_at(
    app: &mut App,
    window: Vec2,
    at: Pos2,
    mut panels: impl FnMut(&mut App, &mut Ui),
) -> Vec<String> {
    let ctx = context();
    ctx.all_styles_mut(|style| style.interaction.tooltip_delay = 0.0);
    let mut draw = |ui: &mut Ui| panels(app, ui);
    let pointer = egui::Event::PointerMoved(at);
    draw_frame(&ctx, window, vec![pointer], &mut draw);
    let tree = draw_later(&ctx, window, draw);
    let labels = tree.nodes.iter().map(|(_, node)| node);
    let labels = labels.filter(|node| node.role() == Role::Label);
    let texts = labels.filter_map(|label| label.value());
    texts.map(str::to_owned).collect()
}

// The bottom bar under an empty tab.
fn draw_bottom_bar(app: &mut App, ui: &mut Ui) {
    let states = ProcessStatesGui::new(app);
    app.bottom_panel(ui, &KeyPressed::None, false, &states);
    egui::CentralPanel::default().show(ui, |_| {});
}

impl Screen {
    fn drawn(app: &mut App, size: Vec2, panels: impl FnMut(&mut App, &mut Ui)) -> Self {
        // Sizes settle after the first frames.
        Self::drawn_over(3, app, size, panels)
    }

    // The last of `frames` frames.
    fn drawn_over(
        frames: usize,
        app: &mut App,
        size: Vec2,
        mut panels: impl FnMut(&mut App, &mut Ui),
    ) -> Self {
        let ctx = context();
        let window = Rect::from_min_size(pos2(0.0, 0.0), size);
        let mut screen = Self {
            window,
            taken: Rect::NOTHING,
            widgets: vec![],
            separators: vec![],
            frames: vec![],
            fills: vec![],
            lines: vec![],
            disabled: vec![],
            passes: 0,
            repaints: false,
        };
        for _ in 0..frames {
            let input = RawInput {
                screen_rect: Some(window),
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                panels(app, ui);
                // The root rect ends at the window. The part of a bar outside it is added here.
                let bar = |id| egui::PanelState::load(ui.ctx(), id);
                let bars = ["top", "question_buttons"].map(egui::Id::new).into_iter();
                let bars = bars.chain([App::bottom_bar_id(app.tab)]);
                let bars = bars.filter_map(bar).map(|bar| bar.outer_rect);
                screen.taken = bars.fold(ui.min_rect(), Rect::union);
            });
            let update = output.platform_output.accesskit_update.take().unwrap();
            // egui paints a message over two widgets that share an id.
            let texts = output.shapes.iter().filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) => Some(text.galley.text().to_owned()),
                _ => None,
            });
            let shared_ids: Vec<String> = texts.filter(|text| text.starts_with("🔥")).collect();
            screen.passes = output.platform_output.num_completed_passes;
            let root = &output.viewport_output[&egui::ViewportId::ROOT];
            screen.repaints = root.repaint_delay.is_zero();
            let mut painted: Vec<_> = output.shapes.drain(..).map(|c| c.shape).collect();
            screen.separators.clear();
            screen.frames.clear();
            screen.fills.clear();
            while let Some(shape) = painted.pop() {
                match shape {
                    Shape::Vec(shapes) => painted.extend(shapes),
                    Shape::LineSegment { points, .. } if points[0].x == points[1].x => {
                        screen.separators.push(points)
                    }
                    Shape::Rect(rect) => {
                        let bordered = !rect.stroke.is_empty();
                        screen.frames.extend(bordered.then_some(rect.rect));
                        let filled = rect.fill.a() > 0;
                        screen.fills.extend(filled.then_some(rect.rect));
                    }
                    _ => {}
                }
            }
            output.drop_without_applying_deltas();
            assert_eq!(shared_ids, <[String; 0]>::default());
            let widget = |node: &egui::accesskit::Node| {
                let b = node.bounds()?;
                let rect = Rect::from_min_max(
                    pos2(b.x0 as f32, b.y0 as f32),
                    pos2(b.x1 as f32, b.y1 as f32),
                );
                let text = node.label().or(node.value()).unwrap_or_default();
                Some((node.role(), text.to_owned(), rect))
            };
            screen.widgets = update.nodes.iter().filter_map(|(_, n)| widget(n)).collect();
            let disabled = update.nodes.iter().filter(|(_, n)| n.is_disabled());
            let disabled = disabled.filter_map(|(_, n)| widget(n));
            screen.disabled = disabled.map(|w| w.1).collect();
            screen.disabled.sort_unstable();
            let field = |node: &&(egui::accesskit::NodeId, egui::accesskit::Node)| {
                matches!(node.1.role(), Role::TextInput | Role::MultilineTextInput)
            };
            let fields = update.nodes.iter().filter(field);
            let in_fields: Vec<_> = fields.flat_map(|(_, n)| n.children().to_vec()).collect();
            let line = |(id, node): &(egui::accesskit::NodeId, egui::accesskit::Node)| {
                let shown = node.role() == Role::TextRun && !in_fields.contains(id);
                let text = node.value().unwrap_or_default().trim_end_matches('\n');
                shown.then(|| text.to_owned())
            };
            screen.lines = update.nodes.iter().filter_map(line).collect();
        }
        screen
    }

    fn question(app: &mut App, size: Vec2) -> Self {
        Self::drawn(app, size, draw_question)
    }

    // The first frame of the quit question, after two frames of a debug screen.
    fn quit_question_after_a_debug_screen() -> Self {
        let mut app = app();
        app.error_state
            .set("Debug", ErrorFerris::Cute, ErrorButtons::Debug);
        Self::drawn(&mut app, SMALLEST, |app, ui| {
            if key_pass(ui) {
                app.error_state.reset();
                app.ask_quit_confirmation();
            }
            draw_question(app, ui);
        })
    }

    // The frame where Escape answers the quit question, asked before the tabs were ever
    // drawn. The tabs replace the question in that frame.
    fn quit_question_after_escape() -> Self {
        let mut app = app();
        app.ask_quit_confirmation();
        Self::drawn(&mut app, SMALLEST, |app, ui| {
            let key = key_in(ui, &KeyPressed::Esc);
            draw_question_or_tab(app, ui, &key);
        })
    }

    // What `next` draws after the user scrolled `first` down. The scroll is in the second
    // frame: a scroll area knows its length from then on.
    fn after_scrolled(
        app: &mut App,
        mut first: impl FnMut(&mut App, &mut Ui),
        mut next: impl FnMut(&mut App, &mut Ui),
    ) -> Self {
        Self::drawn_over(5, app, SMALLEST, |app, ui| {
            if frame(ui) > 2 {
                return next(app, ui);
            }
            if frame(ui) == 2 {
                let at_once = egui::style::ScrollAnimation::none();
                ui.scroll_with_delta_animation(vec2(0.0, -200.0), at_once);
            }
            first(app, ui);
        })
    }

    // The tab of `app` after it was scrolled down, then replaced by the quit question for
    // `question_frames` frames.
    fn scrolled_page(app: &mut App, question_frames: usize) -> Self {
        Self::after_scrolled(app, draw_page, |app, ui| {
            // The first two frames scroll the page.
            if frame(ui) > 2 + question_frames {
                return draw_page(app, ui);
            }
            app.ask_quit_confirmation();
            draw_question(app, ui);
            app.error_state.reset();
        })
    }

    // `page` in the central panel of a window `size`, twelve frames after a window `first`.
    fn page_resized(first: Vec2, size: Vec2, page: impl Fn(&mut Ui)) -> Self {
        Self::drawn_over(24, &mut app(), first.max(size), |_, ui| {
            let sizes = [size, first];
            ui.set_max_size(sizes[usize::from(frame(ui) <= 12)]);
            super::page_panel(ui, "page", &page);
        })
    }

    fn page(size: Vec2, page: impl Fn(&mut Ui)) -> Self {
        Self::page_resized(size, size, page)
    }

    // The top and bottom bars around an empty tab.
    fn bars(app: &mut App, size: Vec2) -> Self {
        Self::drawn(app, size, |app, ui| {
            app.top_panel(ui);
            draw_bottom_bar(app, ui);
        })
    }

    fn tab(app: &mut App, size: Vec2) -> Self {
        Self::drawn(app, size, draw_tab)
    }

    fn bottom_bar(app: &mut App, size: Vec2) -> Self {
        Self::drawn(app, size, draw_bottom_bar)
    }

    // The bottom bar in the frame where `key` is pressed. The bar is stacked, and its
    // buttons need the width of one more button to fit on one line.
    fn bottom_bar_on_key(app: &mut App, key: KeyPressed) -> Self {
        Self::drawn(app, vec2(1255.0, DEFAULT.y), |app, ui| {
            let key = key_in(ui, &key);
            let states = ProcessStatesGui::new(app);
            app.bottom_panel(ui, &key, false, &states);
        })
    }

    // The bottom bar under an empty tab in a window `size`, after two frames of a window
    // `first`.
    fn bottom_bar_resized(app: &mut App, first: Vec2, size: Vec2) -> Self {
        Self::drawn_over(5, app, size, |app, ui| {
            if frame(ui) < 3 {
                ui.set_max_size(first);
            }
            draw_bottom_bar(app, ui);
        })
    }

    // The update settings between the bars, half a second after they opened in a window
    // `size`, with the animations of the app.
    fn update_settings_after_half_a_second(size: Vec2) -> Self {
        let mut app = app_with_fixed_texts(Tab::Settings);
        app.state.gupax.submenu = SubmenuGupax::Updates;
        Self::drawn_over(30, &mut app, size, |app, ui| {
            let pace = egui::Style::default().animation_time;
            ui.ctx().all_styles_mut(|style| style.animation_time = pace);
            draw_tab(app, ui);
        })
    }

    // The `frames`th frame of the tab `to`, after three frames of the tab `from`.
    fn tab_switched(from: Tab, to: Tab, frames: usize, size: Vec2) -> Self {
        let mut app = app_with_fixed_texts(from);
        Self::drawn_over(3 + frames, &mut app, size, |app, ui| {
            if frame(ui) == 4 {
                app.tab = to;
            }
            draw_tab(app, ui);
        })
    }

    fn inside(&self, rect: Rect) -> bool {
        self.window.expand(0.5).contains_rect(rect)
    }

    // Width and height out of reach, in points.
    fn out_of_reach(&self) -> (i32, i32) {
        let before = self.window.min - self.taken.min;
        let past = (self.taken.max - self.window.max).max(before);
        let past = past.max(Vec2::ZERO);
        (past.x.round() as i32, past.y.round() as i32)
    }

    fn of_role(&self, role: Role) -> Vec<&Widget> {
        self.widgets.iter().filter(|w| w.0 == role).collect()
    }

    fn named(&self, names: &[&str]) -> Vec<&Widget> {
        let named = |w: &&Widget| names.contains(&w.1.as_str());
        self.widgets.iter().filter(named).collect()
    }

    fn greyed_out<const N: usize>(&self, names: [&str; N]) -> [bool; N] {
        names.map(|name| self.disabled.contains(&self.named(&[name])[0].1))
    }

    // Texts of the `widgets` that go past an edge of the window.
    fn cut_of<'a>(&self, widgets: &[&'a Widget]) -> Vec<&'a str> {
        let cut = widgets.iter().filter(|w| !self.inside(w.2));
        cut.map(|w| w.1.as_str()).collect()
    }

    // Checks that `count` buttons are shown whole and that the rest is within reach.
    #[track_caller]
    fn assert_buttons(&self, count: usize) {
        let buttons = self.of_role(Role::Button);
        assert_eq!(buttons.len(), count);
        assert_eq!(self.cut_of(&buttons), [] as [&str; 0]);
        assert_eq!(self.out_of_reach(), (0, 0));
    }

    fn scroll_bars(&self) -> usize {
        self.of_role(Role::ScrollBar).len()
    }

    fn scroll_bar(&self) -> Rect {
        self.of_role(Role::ScrollBar)[0].2
    }

    fn shows_vertical_bar(&self) -> bool {
        let bars = self.of_role(Role::ScrollBar);
        let of_bar = |fill: &Rect| {
            bars.iter()
                .any(|bar| bar.2.expand(0.5).contains_rect(*fill))
        };
        let vertical = |fill: &Rect| fill.height() > fill.width();
        let in_view = |fill: &Rect| fill.intersect(self.window).is_positive();
        let rail = |fill: &Rect| of_bar(fill) && vertical(fill) && in_view(fill);
        self.fills.iter().any(rail)
    }

    // Whether widgets go below the window with no scroll bar in view to reach them.
    fn hides_what_is_below(&self) -> bool {
        let bottoms = self.widgets.iter().map(|w| w.2.bottom());
        let below = bottoms.fold(0.0, f32::max) > self.window.bottom() + 0.5;
        below && !self.shows_vertical_bar()
    }

    // The background of the console, the largest one after the background of the window.
    fn console(&self) -> Rect {
        let fills = self.fills.iter().filter(|fill| **fill != self.window);
        *fills.max_by(|a, b| a.area().total_cmp(&b.area())).unwrap()
    }

    // Pairs of texts and controls that overlap.
    fn overlaps(&self) -> Vec<String> {
        let roles = [
            Role::Label,
            Role::Button,
            Role::CheckBox,
            Role::ComboBox,
            Role::Link,
            Role::TextInput,
            Role::ProgressIndicator,
        ];
        let widgets = self.widgets.iter().filter(|w| roles.contains(&w.0));
        let widgets: Vec<_> = widgets.collect();
        let pairs = widgets.iter().enumerate();
        let pairs = pairs.flat_map(|(nr, a)| widgets[nr + 1..].iter().map(move |b| (a, b)));
        let over = pairs.filter(|(a, b)| a.2.shrink(1.0).intersects(b.2.shrink(1.0)));
        over.map(|(a, b)| format!("{a:?} {b:?}")).collect()
    }

    fn page_scrolls_sideways(&self) -> bool {
        // Only the scroll bar of the page starts at the left edge of the window.
        let bars = self.of_role(Role::ScrollBar);
        bars.iter().any(|bar| bar.2.left() == 0.0)
    }

    // Top of the highest widget that scrolls with the page.
    fn content_top(&self) -> f32 {
        let content = self.widgets.iter().filter(|w| w.0 != Role::ScrollBar);
        content.map(|w| w.2.top()).fold(f32::INFINITY, f32::min)
    }

    // Texts that start left of the window, where the user cannot scroll.
    fn cut_on_the_left(&self) -> Vec<&str> {
        let cut = self.widgets.iter().filter(|w| w.2.left() < 0.0);
        cut.map(|w| w.1.as_str()).collect()
    }

    fn cut_among(&self, names: &[&str]) -> Vec<&str> {
        self.cut_of(&self.named(names))
    }

    // Widgets whose tops are less than 10 points apart share a line.
    fn lines_of(&self, names: &[&str]) -> usize {
        let mut tops: Vec<f32> = self.named(names).iter().map(|w| w.2.top()).collect();
        tops.sort_by(f32::total_cmp);
        tops.dedup_by(|below, above| *below - *above < 10.0);
        tops.len()
    }

    fn lines_in(&self, text: &str) -> usize {
        let part = |line: &&String| !line.trim().is_empty() && text.contains(line.trim());
        self.lines.iter().filter(part).count()
    }

    // The number of separators between `name` and the right border of the frame around it.
    fn separators_after(&self, name: &str) -> usize {
        let widget = self.named(&[name])[0].2;
        // A button has a frame of its own on its edges: this looks for a larger one.
        let around = |frame: &&Rect| frame.contains_rect(widget.expand(2.0));
        let smallest = |a: &&Rect, b: &&Rect| a.area().total_cmp(&b.area());
        let frame = self.frames.iter().filter(around).min_by(smallest).unwrap();
        let after = |line: &&[Pos2; 2]| {
            let middle = (line[0].y + line[1].y) / 2.0;
            let x = line[0].x;
            x > widget.right() && x < frame.right() && frame.y_range().contains(middle)
        };
        self.separators.iter().filter(after).count()
    }

    fn lefts(&self, names: &[&str]) -> Vec<f32> {
        let left = |name: &&str| self.named(&[*name])[0].2.left();
        names.iter().map(left).collect()
    }

    fn separators_out_of_frames(&self) -> usize {
        let framed = |line: &[Pos2; 2], frame: &Rect| {
            line.iter().all(|end| frame.expand(0.5).contains(*end))
        };
        let inside = |line: &&[Pos2; 2]| self.frames.iter().any(|frame| framed(line, frame));
        self.separators.iter().filter(|line| !inside(line)).count()
    }

    // The number of frames that go into the margin of 8 points at the sides of the window.
    fn frames_in_the_margin(&self) -> usize {
        let sides = self.window.x_range().shrink(7.5);
        let passes =
            |frame: &&Rect| !(sides.contains(frame.left()) && sides.contains(frame.right()));
        self.frames.iter().filter(passes).count()
    }

    fn cut(&self) -> Vec<&str> {
        let texts = self.widgets.iter().filter(|w| !w.1.is_empty());
        self.cut_of(&texts.collect::<Vec<_>>())
    }
}

pub fn app() -> App {
    App::in_memory(Instant::now(), sysinfo::System::new(), vec![])
}

fn quit_question(size: Vec2) -> Screen {
    let mut app = app();
    app.ask_quit_confirmation();
    Screen::question(&mut app, size)
}

fn message(text: &str, buttons: ErrorButtons, size: Vec2) -> Screen {
    let mut app = app();
    app.error_state.set(text, ErrorFerris::Error, buttons);
    Screen::question(&mut app, size)
}

#[test]
fn quit_question_keeps_stay_and_quit_on_a_1366x768_screen() {
    quit_question(MAXIMIZED_1366X768).assert_buttons(2);
}

#[test]
fn quit_question_keeps_stay_and_quit_in_the_smallest_window() {
    quit_question(SMALLEST).assert_buttons(2);
}

#[test]
fn question_open_while_the_window_shrinks_is_drawn() {
    let mut app = app();
    app.ask_quit_confirmation();
    let screen = Screen::drawn_over(6, &mut app, LARGEST, |app, ui| {
        let sizes = [SMALLEST, LARGEST];
        ui.set_max_size(sizes[usize::from(frame(ui) <= 3)]);
        draw_question(app, ui);
    });
    assert_eq!(screen.named(&["Stay"]).len(), 1);
}

#[test]
fn quit_question_after_a_debug_screen_shows_stay_and_quit_at_once() {
    Screen::quit_question_after_a_debug_screen().assert_buttons(2);
}

#[test]
fn escape_on_the_quit_question_shows_no_error() {
    let screen = Screen::quit_question_after_escape();
    assert_eq!(screen.named(&["Unknown Error"]).len(), 0);
}

#[test]
fn click_on_stay_shows_the_tabs_at_once() {
    let mut app = app();
    app.ask_quit_confirmation();
    let tree = click(&mut app, "Stay", |app, ui| {
        draw_question_or_tab(app, ui, &KeyPressed::None)
    });
    let mut texts = tree.nodes.iter().filter_map(|(_, node)| node.label());
    assert!(texts.any(|text| text == "Save"));
}

fn button_places(tree: &TreeUpdate) -> Vec<String> {
    let buttons = tree.nodes.iter().map(|(_, node)| node);
    let buttons = buttons.filter(|node| node.role() == Role::Button);
    let places = buttons.map(|node| format!("{:?} {:?}", node.label(), node.bounds()));
    let mut places: Vec<String> = places.collect();
    places.sort_unstable();
    places
}

#[test]
fn bottom_bar_stands_in_its_place_after_a_question_during_which_the_window_shrank() {
    let mut app = app_with_fixed_texts(Tab::Node);
    let ctx = context();
    // A window of 640x540 at scale 1.1.
    let (large, small) = (DEFAULT / 1.1, vec2(640.0, 540.0) / 1.1);
    let draw = |app: &mut App, size, events| {
        draw_frame(&ctx, size, events, |ui| {
            draw_question_or_tab(app, ui, &KeyPressed::None)
        })
    };
    draw(&mut app, large, vec![]);
    draw(&mut app, large, vec![]);
    app.ask_quit_confirmation();
    draw(&mut app, large, vec![]);
    draw(&mut app, small, vec![]);
    let question = draw(&mut app, small, vec![]);
    let answered = draw(&mut app, small, vec![click_on(&question, "Stay")]);
    let next = draw(&mut app, small, vec![]);
    assert_eq!(button_places(&answered), button_places(&next));
}

#[test]
fn tabs_that_replace_a_first_question_show_their_bottom_bar_at_once() {
    let screen = Screen::quit_question_after_escape();
    let tabs = Screen::tab(&mut app(), SMALLEST);
    assert_ne!(tabs.frames.len(), 0);
    assert_eq!(screen.frames.len(), tabs.frames.len());
}

#[test]
fn reset_question_keeps_yes_and_no_in_the_smallest_window() {
    message("State read fail", ErrorButtons::ResetState, SMALLEST).assert_buttons(2);
}

// The error of a settings file that Gupax can not read.
const STATE_ERROR: &str = "State file: TOML parse error at line 3, column 15\n  |\n\
    3 | payout_view = Latest\n  |               ^\ninvalid string\nexpected `\"`, `'`\n\
    in TOML source string\n\nTry deleting: /home/user/.local/share/gupax/state.toml\n\n\
    (Warning: this will delete your Gupax settings)\n\n";

// The first window on a screen of 1366x768.
const FIRST_ON_1366X768: Vec2 = vec2(1280.0, 668.0);

#[test]
fn reset_question_stands_above_yes_in_any_window() {
    let questions = [
        (
            ErrorButtons::ResetState,
            "Reset Gupax state? (Your settings)",
        ),
        (ErrorButtons::ResetNode, "Reset the manual node list?"),
    ];
    for (buttons, question) in questions {
        for size in [SMALLEST, SMALLEST / 2.0, FIRST_ON_1366X768, DEFAULT] {
            let screen = message(STATE_ERROR, buttons.clone(), size);
            let [question, yes] = [question, "Yes"].map(|text| screen.named(&[text])[0].2);
            assert!(question.top() >= 0.0 && question.bottom() <= yes.top());
        }
    }
}

#[test]
fn messages_are_whole_in_the_first_window_on_a_1366x768_screen() {
    let messages = [
        (STATE_ERROR, ErrorButtons::ResetState),
        (STATE_ERROR, ErrorButtons::Quit),
        (
            crate::NODE_START_DETECT_VALID,
            ErrorButtons::UseDetectedLocalNode((1, 2)),
        ),
        (crate::NODE_START_DETECT_NON_VALID, ErrorButtons::Okay),
        ("A short message\n\n", ErrorButtons::Okay),
        (
            "Gupax was launched as Administrator!",
            ErrorButtons::WindowsAdmin,
        ),
    ];
    let bars =
        messages.map(|(text, buttons)| message(text, buttons, FIRST_ON_1366X768).scroll_bars());
    assert_eq!(bars, [0; 6]);
}

#[test]
fn warning_about_the_administrator_is_whole_in_small_windows() {
    let text = "Gupax was launched as Administrator!\nThis is not useful since Gupax v2.0.0";
    let bars = [SMALLEST, FIRST_ON_1366X768 / 1.5]
        .map(|size| message(text, ErrorButtons::WindowsAdmin, size).scroll_bars());
    assert_eq!(bars, [0; 2]);
}

#[test]
fn picture_too_small_to_make_out_is_left_out() {
    // The text leaves 54 points to the picture, then 24.
    let pictures = [608.0, 568.0].map(|height| {
        let window = vec2(FIRST_ON_1366X768.x, height);
        let screen = message(STATE_ERROR, ErrorButtons::ResetState, window);
        screen.of_role(Role::Image).len()
    });
    assert_eq!(pictures, [1, 0]);
}

#[test]
fn blank_lines_at_the_end_of_a_message_take_no_room() {
    let texts = ["A short message", "A short message\n\n"];
    let [short, blank] = texts.map(|text| {
        let screen = message(text, ErrorButtons::Okay, DEFAULT);
        screen.named(&["A short message"])[0].2
    });
    assert_eq!(short, blank);
}

#[test]
fn picture_of_a_question_takes_a_third_where_the_text_leaves_it() {
    let picture = |text: &str| {
        let screen = message(text, ErrorButtons::Okay, DEFAULT);
        screen.of_role(Role::Image)[0].2.height().round()
    };
    let long = "A line of a long message\n".repeat(20);
    assert_eq!(picture("A short message"), 228.0);
    assert!(picture(&long) < 200.0);
}

// The shapes and the widgets of the third frame of `app` with its theme, in a window of `size`.
fn painted(
    app: &mut App,
    size: Vec2,
    mut panels: impl FnMut(&mut App, &mut Ui),
) -> (Vec<Shape>, TreeUpdate) {
    let ctx = context();
    app.set_theme(&ctx);
    let mut draw = || {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| panels(app, ui));
        let tree = output.platform_output.accesskit_update.take().unwrap();
        let mut shapes = vec![];
        let mut painted: Vec<Shape> = output.shapes.drain(..).map(|c| c.shape).collect();
        while let Some(shape) = painted.pop() {
            match shape {
                Shape::Vec(inner) => painted.extend(inner),
                shape => shapes.push(shape),
            }
        }
        output.drop_without_applying_deltas();
        (shapes, tree)
    };
    draw();
    draw();
    draw()
}

// The difference of gray between the rail and the handle of each scroll bar.
fn scroll_bar_contrasts(app: &mut App, size: Vec2) -> Vec<u8> {
    let (shapes, tree) = painted(app, size, draw_tab);
    let nodes = tree.nodes.iter().map(|(_, node)| node);
    let bars = nodes.filter(|node| node.role() == Role::ScrollBar);
    let bars = bars.map(|bar| {
        let bar = bar.bounds().unwrap();
        let min = pos2(bar.x0 as f32, bar.y0 as f32);
        let bar = Rect::from_min_max(min, pos2(bar.x1 as f32, bar.y1 as f32)).expand(1.0);
        let grays = shapes.iter().filter_map(|shape| match shape {
            Shape::Rect(rect) if bar.contains_rect(rect.rect) => Some(rect.fill.r()),
            _ => None,
        });
        let grays: Vec<u8> = grays.collect();
        grays.iter().max().unwrap() - grays.iter().min().unwrap()
    });
    bars.collect()
}

#[test]
fn scroll_bars_stand_out_in_the_light_theme() {
    let mut app = app_on_simple(Tab::P2pool, true);
    app.state.gupax.theme = GupaxTheme::Light;
    let contrasts = scroll_bar_contrasts(&mut app, SMALLEST_AT_SCALE_2);
    // The top bar, the page and the bottom bar.
    assert!(contrasts.len() >= 3, "{contrasts:?}");
    assert!(contrasts.iter().all(|gray| *gray > 50), "{contrasts:?}");
}

#[test]
fn scroll_bars_stand_out_in_the_light_theme_after_a_change_of_scale() {
    let mut app = app();
    app.state.gupax.theme = GupaxTheme::Light;
    let ctx = context();
    app.set_theme(&ctx);
    init_text_styles(&ctx, 1.0);
    assert!(ctx.global_style().spacing.scroll.foreground_color);
}

// The color of the text that starts with `start`, drawn by `panels` in the dark theme.
fn text_color(app: &mut App, start: &str, panels: fn(&mut App, &mut Ui)) -> egui::Color32 {
    let (shapes, _) = painted(app, DEFAULT, panels);
    let mut colors = shapes.iter().filter_map(|shape| match shape {
        Shape::Text(text) if text.galley.text().starts_with(start) => {
            let section = text.galley.job.sections[0].format.color;
            let placeholder = section == egui::Color32::PLACEHOLDER;
            let color = if placeholder {
                text.fallback_color
            } else {
                section
            };
            Some(text.override_text_color.unwrap_or(color))
        }
        _ => None,
    });
    colors.next().unwrap()
}

#[test]
fn date_picker_keeps_its_buttons_in_a_low_window() {
    let mut app = app_on_status(SubmenuStatus::P2pool);
    let ctx = context();
    let window = SMALLEST / 1.5;
    let mut draw = |events| draw_frame(&ctx, window, events, |ui| draw_page(&mut app, ui));
    let page = draw(vec![]);
    draw(vec![click_on(&page, "📅")]);
    draw(vec![]);
    draw(vec![]);
    let picker = draw(vec![]);
    let nodes = picker.nodes.iter().map(|(_, node)| node);
    let mut save = nodes.filter(|node| node.label() == Some("Save"));
    let end = save.next().unwrap().bounds().unwrap().y1;
    assert!(end <= f64::from(window.y), "{end}");
}

#[test]
fn link_of_the_administrator_warning_has_the_color_of_a_link() {
    let mut app = app();
    app.error_state
        .set("Text", ErrorFerris::Error, ErrorButtons::WindowsAdmin);
    let color = text_color(&mut app, "Click here", draw_question);
    assert_eq!(color, crate::VISUALS_GUPAX_DARK.hyperlink_color);
}

#[test]
fn lines_of_a_message_are_centered() {
    let text = "The first line of this message is the longest one\na short line";
    let screen = message(text, ErrorButtons::Okay, DEFAULT);
    let lines = ["first line", "short line"].map(|part| {
        let runs = screen.of_role(Role::TextRun);
        let line = runs.into_iter().find(|run| run.1.contains(part));
        line.unwrap().2.center().x.round()
    });
    assert_eq!(lines, [DEFAULT.x / 2.0; 2]);
}

#[test]
fn message_keeps_its_okay_button_in_the_smallest_window() {
    message("State read fail", ErrorButtons::Okay, SMALLEST).assert_buttons(1);
}

#[test]
fn quit_question_shows_no_scroll_bar_in_the_default_window() {
    assert_eq!(quit_question(DEFAULT).scroll_bars(), 0);
}

#[test]
fn debug_screen_of_a_short_text_shows_no_scroll_bar() {
    let screen = message("State read fail", ErrorButtons::Debug, DEFAULT);
    assert_eq!(screen.scroll_bars(), 0);
}

#[test]
fn tab_keeps_its_scroll_position_under_a_question() {
    let after = Screen::scrolled_page(&mut app(), 1).content_top();
    assert_eq!(after, Screen::scrolled_page(&mut app(), 0).content_top());
}

fn long_message(title: &'static str) -> impl Fn(&mut App, &mut Ui) {
    move |app, ui| {
        let text = format!("{title}{}", "\nline".repeat(40));
        app.error_state
            .set(text, ErrorFerris::Error, ErrorButtons::Okay);
        draw_question(app, ui);
    }
}

// Tops of what `next` draws: after the user scrolled `first` down, then on its own.
fn tops(first: impl Fn(&mut App, &mut Ui), next: impl Fn(&mut App, &mut Ui)) -> [f32; 2] {
    let after = Screen::after_scrolled(&mut app(), first, &next);
    let alone = Screen::drawn(&mut app(), SMALLEST, &next);
    [after.content_top(), alone.content_top()]
}

#[test]
fn question_opens_at_its_top_after_another_question_scrolled_down() {
    let [after, alone] = tops(long_message("First"), long_message("Second"));
    assert_eq!(after, alone);
}

#[test]
fn tab_opens_at_its_top_after_another_tab_scrolled_down() {
    let status = |app: &mut App, ui: &mut Ui| {
        app.tab = Tab::Status;
        app.state.status.submenu = SubmenuStatus::P2pool;
        draw_page(app, ui);
    };
    let [after, alone] = tops(draw_page, status);
    assert_eq!(after, alone);
}

#[test]
fn node_console_keeps_its_height_from_simple_to_advanced_settings() {
    let mut app = app_on(Tab::Node);
    // The Advanced settings, then the Simple ones with a higher console, then the Advanced ones.
    let screen = Screen::drawn_over(9, &mut app, DEFAULT, |app, ui| {
        app.state.node.simple = (4..=6).contains(&frame(ui));
        let heights = [app.state.node.console_height, 500];
        app.state.node.console_height = heights[usize::from(frame(ui) == 4)];
        draw_page(app, ui);
    });
    assert_eq!(screen.console().height(), 500.0);
    assert_eq!(app.state.node.console_height, 500);
}

// The first line in view of a Node console after the user scrolled it up in the Simple settings.
// Three more frames follow, in the Simple settings if `simple`, else in the Advanced ones.
fn node_console_line(simple: bool) -> String {
    let mut app = app_on(Tab::Node);
    let output: Vec<String> = (100..300).map(|nr| format!("output {nr}")).collect();
    app.node_api.lock().unwrap().output = output.join("\n");
    let screen = Screen::drawn_over(6, &mut app, DEFAULT, |app, ui| {
        app.state.node.simple = simple || frame(ui) <= 3;
        if frame(ui) == 3 {
            let at_once = egui::style::ScrollAnimation::none();
            ui.scroll_with_delta_animation(vec2(0.0, 500.0), at_once);
        }
        draw_page(app, ui);
    });
    let output = screen.lines.into_iter().filter(|l| l.contains("output"));
    output.min().unwrap()
}

#[test]
fn node_console_keeps_its_scroll_position_from_simple_to_advanced_settings() {
    assert_eq!(node_console_line(false), node_console_line(true));
    assert!(node_console_line(true).as_str() < "output 270");
}

#[test]
fn console_opened_in_a_window_lower_than_its_height_keeps_that_height_in_the_settings() {
    let mut app = app_on(Tab::Node);
    let height = app.state.node.console_height;
    Screen::drawn_over(5, &mut app, vec2(SMALLEST.x, height as f32), draw_page);
    assert_eq!(app.state.node.console_height, height);
}

#[test]
fn console_opened_in_a_low_window_takes_its_height_once_the_window_is_high_enough() {
    let mut app = app_on(Tab::Node);
    let ctx = context();
    let low = vec2(DEFAULT.x, 300.0);
    draw_frame(&ctx, low, vec![], |ui| draw_page(&mut app, ui));
    draw_frame(&ctx, DEFAULT, vec![], |ui| draw_page(&mut app, ui));
    let tree = draw_frame(&ctx, DEFAULT, vec![], |ui| draw_page(&mut app, ui));
    let fresh = draw_frame(&context(), DEFAULT, vec![], |ui| draw_page(&mut app, ui));
    assert_eq!(end_of(&tree), end_of(&fresh));
}

#[test]
fn console_keeps_its_height_in_a_lower_window_that_gets_a_little_higher() {
    let mut app = app_on(Tab::Node);
    app.state.node.console_height = 800;
    let ctx = context();
    let mut end = |height| {
        let window = vec2(DEFAULT.x, height);
        let mut draw = || draw_frame(&ctx, window, vec![], |ui| draw_page(&mut app, ui));
        drop(draw());
        end_of(&draw())
    };
    let opened = end(700.0);
    assert_eq!([480.0, 490.0].map(end), [opened; 2]);
}

// Height of the Node console in the settings after the user dragged its corner by `points`. It was
// 360.
fn dragged_console(points: f32) -> u32 {
    let mut app = app_on(Tab::Node);
    app.state.node.console_height = 360;
    let console = Screen::drawn(&mut app, DEFAULT, draw_page).console();
    // The corner to drag is 12 points wide. The drag starts at its middle.
    let corner = console.max - vec2(6.0, 6.0);
    drag(&mut app, corner, vec2(0.0, points), draw_page);
    app.state.node.console_height
}

#[test]
fn console_dragged_higher_changes_the_settings() {
    assert_eq!(dragged_console(40.0), 400);
}

#[test]
fn console_dragged_lower_changes_the_settings() {
    assert_eq!(dragged_console(-40.0), 320);
}

#[test]
fn console_takes_the_height_its_settings_return_to() {
    let mut app = app_on(Tab::Node);
    let screen = Screen::drawn(&mut app, DEFAULT, |app, ui| {
        app.state.node.console_height = [360, 300][usize::from(frame(ui) == 1)];
        draw_page(app, ui);
    });
    assert_eq!(screen.console().height(), 360.0);
    assert_eq!(app.state.node.console_height, 360);
}

fn settings(submenu: SubmenuGupax) -> impl Fn(&mut App, &mut Ui) {
    move |app, ui| {
        app.tab = Tab::Settings;
        app.state.gupax.submenu = submenu;
        draw_page(app, ui);
    }
}

#[test]
fn submenu_opens_at_its_top_after_another_submenu_scrolled_down() {
    let updates = settings(SubmenuGupax::Updates);
    let advanced = settings(SubmenuGupax::Advanced);
    let [after, alone] = tops(advanced, updates);
    assert_eq!(after, alone);
}

// A window lower than `page_150_high`.
const LOW: Vec2 = vec2(300.0, 100.0);

fn page_150_high(ui: &mut Ui) {
    ui.allocate_space(vec2(50.0, 150.0));
}

fn page_width(size: Vec2, height: f32) -> f32 {
    let width = std::cell::Cell::new(0.0);
    Screen::page(size, |ui| {
        width.set(ui.available_width());
        ui.allocate_space(vec2(50.0, height));
    });
    width.get()
}

#[test]
fn page_keeps_its_width_beside_its_scroll_bar() {
    assert_eq!(page_width(LOW, 150.0), page_width(LOW, 50.0));
}

#[test]
fn page_scroll_bar_stands_in_the_margin_of_the_page() {
    let bar = Screen::page(LOW, page_150_high).scroll_bar();
    let margin = f32::from(
        egui::Frame::central_panel(&context().global_style())
            .inner_margin
            .right,
    );
    assert_eq!(bar.x_range(), LOW.x - margin..=LOW.x);
}

#[test]
fn page_scroll_bar_keeps_its_width_while_idle() {
    let screen = Screen::page(LOW, page_150_high);
    let bar = screen.scroll_bar();
    let painted = screen.fills.iter().filter(|fill| bar.contains_rect(**fill));
    let widths: Vec<f32> = painted.map(|fill| fill.width()).collect();
    assert_eq!(widths, [bar.width(); 2]);
}

#[test]
fn page_scroll_bar_stays_inside_a_page_50_points_high() {
    let screen = Screen::page(vec2(300.0, 50.0), page_150_high);
    assert!(screen.inside(screen.scroll_bar()));
}

#[test]
fn page_lower_than_its_margins_is_drawn() {
    // Some window managers ignore the smallest size of a window.
    assert_ne!(
        Screen::page(vec2(300.0, 12.0), page_150_high).scroll_bars(),
        0
    );
}

#[test]
fn page_that_fills_its_window_shows_no_scroll_bar() {
    // Layout sizes are rounded to 1/32 of a point.
    let page = |ui: &mut Ui| {
        ui.allocate_space(ui.available_size() + Vec2::splat(1.0 / 32.0));
    };
    assert_eq!(Screen::page(LOW, page).scroll_bars(), 0);
}

#[test]
fn page_drops_its_scroll_bar_once_the_window_fits_it() {
    let screen = Screen::page_resized(LOW, vec2(300.0, 300.0), page_150_high);
    assert_eq!(screen.scroll_bars(), 0);
}

// A page higher than a `LOW` window, lower, higher again, then lower.
fn page_higher_twice(ui: &mut Ui) {
    let heights = [150.0, 50.0, 150.0, 50.0];
    ui.allocate_space(vec2(50.0, heights[((frame(ui) - 1) / 6).min(3)]));
}

#[test]
fn page_that_got_higher_twice_drops_its_scroll_bar() {
    assert_eq!(Screen::page(LOW, page_higher_twice).scroll_bars(), 0);
}

#[test]
fn page_as_wide_as_its_window_takes_the_vertical_scroll_bar_alone() {
    let page = |ui: &mut Ui| {
        ui.allocate_space(vec2(ui.available_width(), 150.0));
    };
    assert_eq!(Screen::page(LOW, page).scroll_bars(), 1);
}

#[test]
fn list_inside_a_page_keeps_the_scroll_bar_of_the_app() {
    let list = |ui: &mut Ui| {
        let list = egui::ScrollArea::vertical().max_height(70.0);
        list.show(ui, page_150_high);
    };
    let app_bar = context().global_style().spacing.scroll.bar_width;
    assert_eq!(Screen::page(LOW, list).scroll_bar().width(), app_bar);
}

#[test]
fn page_shows_its_scroll_bar_in_the_frame_where_it_passes_the_window() {
    let page = |ui: &mut Ui| {
        let heights = [50.0, 150.0];
        ui.allocate_space(vec2(50.0, heights[usize::from(frame(ui) == 24)]));
    };
    assert_eq!(Screen::page(LOW, page).scroll_bars(), 1);
}

#[test]
fn update_settings_higher_than_the_window_stop_redrawing() {
    let screen = Screen::update_settings_after_half_a_second(vec2(496.0, 300.0));
    assert_eq!((screen.passes, screen.repaints), (1, false));
}

const TABS: [&str; 8] = [
    "About", "Status", "Settings", "Node", "P2pool", "Xmrig", "Proxy", "Xvb",
];

fn app_with_every_process() -> App {
    let mut app = app();
    app.state.gupax.show_processes = vec![
        ProcessName::Node,
        ProcessName::P2pool,
        ProcessName::Xmrig,
        ProcessName::XmrigProxy,
        ProcessName::Xvb,
    ];
    app
}

#[test]
fn top_bar_keeps_its_eight_tabs_in_the_smallest_window() {
    let screen = Screen::bars(&mut app_with_every_process(), SMALLEST);
    assert_eq!(screen.named(&TABS).len(), 8);
    assert_eq!(screen.cut_among(&TABS), [] as [&str; 0]);
}

#[test]
fn top_bar_keeps_its_five_default_tabs_on_one_line_in_the_smallest_window() {
    let screen = Screen::bars(&mut app(), SMALLEST);
    assert_eq!(screen.named(&TABS).len(), 5);
    assert_eq!(screen.cut_among(&TABS), [] as [&str; 0]);
    assert_eq!(screen.lines_of(&TABS), 1);
}

#[test]
fn top_bar_keeps_its_eight_tabs_on_one_line_in_the_default_window() {
    let screen = Screen::bars(&mut app_with_every_process(), DEFAULT);
    assert_eq!(screen.cut_among(&TABS), [] as [&str; 0]);
    assert_eq!(screen.lines_of(&TABS), 1);
}

// The difference between the widest and the narrowest tab of `app` in a window of `width`.
fn difference_of_the_tabs(app: &mut App, width: f32) -> f32 {
    let screen = Screen::bars(app, vec2(width, DEFAULT.y));
    let widths = screen.named(&TABS).into_iter().map(|tab| tab.2.width());
    let widest = widths.clone().fold(0.0, f32::max);
    widest - widths.fold(f32::INFINITY, f32::min)
}

#[test]
fn tabs_have_the_same_width_at_every_window_width() {
    let windows = (0..12).map(|nr| 320.0 + nr as f32 * 70.0);
    let differences = windows.map(|width| {
        let every = difference_of_the_tabs(&mut app_with_every_process(), width);
        every.max(difference_of_the_tabs(&mut app(), width))
    });
    assert!(differences.fold(0.0, f32::max) < 0.1);
}

#[test]
fn tabs_stay_grouped_in_the_middle_of_a_very_wide_window() {
    let screen = Screen::bars(&mut app(), LARGEST);
    let tabs = screen.named(&TABS);
    let widths: Vec<f32> = tabs.iter().map(|tab| tab.2.width().round()).collect();
    assert_eq!(widths, [300.0; 5]);
    let place = tabs.iter().fold(Rect::NOTHING, |all, tab| all.union(tab.2));
    assert!(
        (place.center().x - LARGEST.x / 2.0).abs() < 1.0,
        "{place:?}"
    );
}

#[test]
fn tab_selected_with_a_key_comes_into_view_in_the_smallest_window_at_scale_2() {
    let mut app = app_with_every_process();
    let screen = Screen::drawn_over(6, &mut app, SMALLEST_AT_SCALE_2, |app, ui| {
        app.tab = [Tab::About, Tab::Xvb][usize::from(frame(ui) > 3)];
        app.top_panel(ui);
        draw_bottom_bar(app, ui);
    });
    let bar = Rect::from_min_size(Pos2::ZERO, vec2(SMALLEST_AT_SCALE_2.x, 80.0));
    assert!(bar.contains_rect(screen.named(&["Xvb"])[0].2));
}

#[test]
fn default_tab_is_in_view_from_the_start_in_the_smallest_window() {
    let tabs = [Tab::Settings, Tab::Node, Tab::P2pool, Tab::Xmrig, Tab::Xvb];
    let shown = [2.0, 1.8, 1.5].map(|scale| {
        let window = SMALLEST / scale;
        tabs.map(|tab| {
            let screen = Screen::drawn(&mut app_on(tab), window, |app, ui| {
                app.top_panel(ui);
                draw_bottom_bar(app, ui);
            });
            let button = screen.named(&[tab.to_string().as_str()])[0].2;
            button.top() >= 0.0 && button.bottom() <= window.y / 3.0 + 4.0
        })
    });
    assert_eq!(shown, [[true; 5]; 3]);
}

#[test]
fn click_on_a_tab_opens_it() {
    let mut app = app_on(Tab::About);
    click(&mut app, "Node", App::top_panel);
    assert_eq!(app.tab, Tab::Node);
}

#[test]
fn clicked_tab_stays_in_its_place_in_a_scrolled_top_bar() {
    let mut app = app_on(Tab::About);
    let ctx = context();
    let window = SMALLEST / 1.5;
    let mut draw = |events| draw_frame(&ctx, window, events, |ui| draw_tab(&mut app, ui));
    let top = |tree: &TreeUpdate| {
        let mut nodes = tree.nodes.iter().map(|(_, node)| node);
        let node = nodes.find(|node| node.label() == Some("Node"));
        node.unwrap().bounds().unwrap().y0
    };
    draw(vec![]);
    draw(wheel_at(pos2(100.0, 40.0), -60.0));
    (0..30).for_each(|_| drop(draw(vec![])));
    let scrolled = draw(vec![]);
    draw(vec![click_on(&scrolled, "Node")]);
    draw(vec![]);
    let clicked = draw(vec![]);
    // The line of the tab is whole in view.
    assert!((0.0..40.0).contains(&top(&scrolled)), "{}", top(&scrolled));
    assert_eq!(top(&clicked), top(&scrolled));
}

#[test]
fn selected_tab_stays_in_view_once_the_window_shrinks() {
    let mut app = app_on(Tab::Xvb);
    let screen = Screen::drawn_over(6, &mut app, vec2(1000.0, 240.0), |app, ui| {
        let widths = [320.0, 1000.0];
        ui.set_max_width(widths[usize::from(frame(ui) <= 3)]);
        app.top_panel(ui);
        draw_bottom_bar(app, ui);
    });
    // The bar shows 80 points of its tabs.
    assert!(screen.named(&["Xvb"])[0].2.bottom() <= 80.0);
}

#[test]
fn widened_top_bar_returns_to_one_line_as_soon_as_its_tabs_fit() {
    // In a window this low, two lines of tabs take more than a third of the height.
    let screen = Screen::drawn_over(6, &mut app(), vec2(632.0, 380.0), |app, ui| {
        let widths = [632.0, 600.0];
        ui.set_max_width(widths[usize::from(frame(ui) <= 3)]);
        app.top_panel(ui);
        draw_bottom_bar(app, ui);
    });
    assert_eq!(screen.lines_of(&TABS), 1);
}

// Scale 2 is the largest of the settings.
const SMALLEST_AT_SCALE_2: Vec2 = vec2(320.0, 240.0);
const MAXIMIZED_1366X768_AT_SCALE_2: Vec2 = vec2(683.0, 349.0);

#[test]
fn top_bar_is_reachable_in_the_smallest_window_at_scale_2() {
    let screen = Screen::bars(&mut app_with_every_process(), SMALLEST_AT_SCALE_2);
    assert_eq!(screen.named(&TABS).len(), 8);
    assert_eq!(screen.out_of_reach(), (0, 0));
}

fn app_on(tab: Tab) -> App {
    let mut app = app_with_every_process();
    app.tab = tab;
    app
}

fn app_on_status(submenu: SubmenuStatus) -> App {
    let mut app = app_on(Tab::Status);
    app.state.status.submenu = submenu;
    app
}

// The Benchmarks page with the benchmarks of a processor.
fn app_on_benchmarks() -> App {
    let mut app = app_on_status(SubmenuStatus::Benchmarks);
    app.benchmarks = serde_json::from_slice(include_bytes!("../../../assets/cpu.json")).unwrap();
    app
}

fn app_on_settings(submenu: SubmenuGupax) -> App {
    let mut app = app_on(Tab::Settings);
    app.state.gupax.submenu = submenu;
    app
}

fn app_on_p2pool(submenu: SubmenuP2pool) -> App {
    let mut app = app_on(Tab::P2pool);
    app.state.p2pool.submenu = submenu;
    app
}

fn app_on_simple(tab: Tab, simple: bool) -> App {
    let mut app = app_on(tab);
    app.state.node.simple = simple;
    app.state.xmrig.simple = simple;
    app.state.xmrig_proxy.simple = simple;
    app.state.xvb.simple = simple;
    app
}

// How far the end of the page of `app` is below a window `size`, once the user scrolled as far as
// the page goes.
fn left_below_after_scrolling(mut app: App, size: Vec2) -> f64 {
    // A long table of benchmarks scrolls on its own.
    app.benchmarks.truncate(1);
    let ctx = context();
    let mut draw = |ui: &mut Ui| draw_page(&mut app, ui);
    // The pointer is on the margin of the page: a console would take the wheel.
    let wheel = || wheel_at(pos2(3.0, size.y / 2.0), -1000.0);
    (0..12).for_each(|_| drop(draw_frame(&ctx, size, wheel(), &mut draw)));
    end_of(&draw_later(&ctx, size, draw)) - f64::from(size.y)
}

// The tests of every page, from its name and an app that shows it.
macro_rules! pages {
    ($($page:ident: $app:expr;)*) => {$(
        mod $page {
            use super::*;

            #[test]
            fn reachable_in_the_smallest_window() {
                assert_eq!(Screen::tab(&mut $app, SMALLEST).out_of_reach(), (0, 0));
            }

            #[test]
            fn shows_a_scroll_bar_for_what_is_below_the_smallest_window() {
                let screen = Screen::drawn(&mut $app, SMALLEST, draw_page);
                assert!(!screen.hides_what_is_below());
            }

            #[test]
            fn scrolls_to_its_end_in_a_low_window() {
                // One column of settings, then two, then the console beside them.
                let sizes = [SMALLEST.x, DEFAULT.x, 2500.0].map(|width| vec2(width, 240.0));
                let left = sizes.map(|size| left_below_after_scrolling($app, size));
                assert!(left.iter().all(|left| *left < 1.0), "{left:?}");
            }

            #[test]
            fn widgets_stand_apart_in_small_windows() {
                // The bars leave about half of the window to the page.
                let sizes = [SMALLEST, SMALLEST / 1.5, vec2(1000.0, SMALLEST.y)];
                let overlaps = sizes.map(|size| {
                    let page = vec2(size.x, size.y / 2.0);
                    Screen::drawn(&mut $app, page, draw_page).overlaps()
                });
                assert_eq!(overlaps, [[], [], []] as [[String; 0]; 3]);
            }

            #[test]
            fn lines_hold_70_characters_at_most() {
                assert_eq!(tab_long_lines($app), [] as [String; 0]);
            }

            #[test]
            fn fits_the_width_of_a_large_window() {
                let screen = Screen::drawn(&mut $app, vec2(2560.0, DEFAULT.y), draw_page);
                assert!(!screen.page_scrolls_sideways());
            }
        }
    )*};
}

pages! {
    about_tab: app_on(Tab::About);
    status_processes: app_on_status(SubmenuStatus::Processes);
    status_p2pool: app_on_status(SubmenuStatus::P2pool);
    status_benchmarks: app_on_benchmarks();
    simple_settings: app_on_settings(SubmenuGupax::Simple);
    advanced_settings: app_on_settings(SubmenuGupax::Advanced);
    update_settings: app_on_settings(SubmenuGupax::Updates);
    simple_node_tab: app_on_simple(Tab::Node, true);
    advanced_node_tab: app_on_simple(Tab::Node, false);
    simple_p2pool_tab: app_on_p2pool(SubmenuP2pool::Simple);
    advanced_p2pool_tab: app_on_p2pool(SubmenuP2pool::Advanced);
    p2pool_crawler: app_on_p2pool(SubmenuP2pool::Crawler);
    p2pool_crawler_with_found_nodes: app_with_found_nodes();
    simple_xmrig_tab: app_on_simple(Tab::Xmrig, true);
    advanced_xmrig_tab: app_on_simple(Tab::Xmrig, false);
    simple_proxy_tab: app_on_simple(Tab::XmrigProxy, true);
    advanced_proxy_tab: app_on_simple(Tab::XmrigProxy, false);
    simple_xvb_tab: app_on_simple(Tab::Xvb, true);
    advanced_xvb_tab: app_on_simple(Tab::Xvb, false);
}

// The first window on a screen of 1024x768.
const FIRST_ON_1024X768: Vec2 = vec2(944.0, 668.0);

#[test]
fn benchmark_table_fits_the_first_window_on_a_1024x768_screen() {
    let window = vec2(FIRST_ON_1024X768.x, DEFAULT.y);
    let screen = Screen::drawn(&mut app_on_benchmarks(), window, draw_page);
    let last = screen.named(&["Benchmarks"])[0].2;
    assert!(last.right() <= window.x - 8.0, "{last:?}");
}

#[test]
fn long_name_of_a_processor_ends_with_an_ellipsis_in_its_column() {
    let mut app = app_on_benchmarks();
    app.benchmarks[1].cpu = "A long name of a processor ".repeat(4);
    let screen = Screen::drawn(&mut app, DEFAULT, draw_page);
    let name = screen
        .lines
        .iter()
        .find(|line| line.starts_with("A long name"));
    assert!(name.unwrap().ends_with('…'), "{name:?}");
}

#[test]
fn benchmark_bars_tell_processors_apart_in_the_default_window() {
    let screen = Screen::drawn(&mut app_on_benchmarks(), DEFAULT, draw_page);
    let bars = screen.of_role(Role::ProgressIndicator).into_iter();
    let shortest = bars.map(|bar| bar.2.width()).fold(f32::INFINITY, f32::min);
    // egui fills a bar at least by a length equal to its height.
    assert!(shortest > 180.0, "{shortest}");
}

fn default_status_p2pool(size: Vec2) -> Screen {
    let mut app = app();
    app.tab = Tab::Status;
    app.state.status.submenu = SubmenuStatus::P2pool;
    // The longest name of a system.
    app.os = " Windows";
    app.name_version = "Gupax v2.0.1".to_owned();
    Screen::tab(&mut app, size)
}

#[test]
fn bottom_bar_of_the_status_takes_one_line_in_a_window_1024_wide() {
    let screen = default_status_p2pool(vec2(1024.0, 668.0));
    let bar = ["Gupax v2.0.1", "Processes", "Benchmarks", "Save"];
    assert_eq!(screen.lines_of(&bar), 1);
}

#[test]
fn payouts_take_one_line_in_the_first_window_on_a_1024x768_screen() {
    let screen = default_status_p2pool(FIRST_ON_1024X768);
    let payouts = ["Total Payouts: 0", "Latest", "Smallest"];
    assert_eq!(screen.lines_of(&payouts), 1);
}

#[test]
fn units_of_the_hashrate_wait_for_the_manual_mode() {
    let disabled = [false, true].map(|manual| {
        let mut app = app_on_status(SubmenuStatus::P2pool);
        app.state.status.manual_hash = manual;
        let screen = Screen::drawn(&mut app, DEFAULT, draw_page);
        let units = ["Hash", "Kilo", "Mega", "Giga"].map(str::to_owned);
        units.map(|unit| screen.disabled.contains(&unit))
    });
    assert_eq!(disabled, [[true; 4], [false; 4]]);
}

#[test]
fn keyboard_shortcuts_keep_their_lines_in_a_window_of_1000_pixels_at_scale_2() {
    let screen = Screen::drawn(&mut app_on(Tab::About), NARROW, draw_page);
    let mut shortcuts = crate::KEYBOARD_SHORTCUTS.lines();
    assert!(shortcuts.all(|line| screen.lines.contains(&line.to_owned())));
}

#[test]
fn benchmark_bars_stay_in_their_column_in_a_narrow_window() {
    let screen = Screen::drawn(&mut app_on_benchmarks(), NARROW, draw_page);
    let relative = screen.named(&["Relative"])[0].2;
    let bars = screen.of_role(Role::ProgressIndicator).into_iter();
    // The first bar is that of the hashrate.
    let bars = bars.filter(|bar| bar.2.top() > relative.bottom());
    let end = bars.map(|bar| bar.2.right()).fold(0.0, f32::max);
    assert!(end > 0.0 && end <= relative.right(), "{end} {relative:?}");
}

#[test]
fn benchmarks_stand_in_their_columns_from_the_first_frame() {
    let place = |frames| {
        let screen = Screen::drawn_over(frames, &mut app_on_benchmarks(), DEFAULT, draw_page);
        screen
            .named(&["CPU", "High", "Benchmarks"])
            .into_iter()
            .cloned()
            .collect::<Vec<_>>()
    };
    assert_eq!(place(1), place(3));
}

#[test]
fn about_tab_shows_the_start_of_its_lines_in_the_smallest_window_at_scale_2() {
    let screen = Screen::tab(&mut app_on(Tab::About), SMALLEST_AT_SCALE_2);
    assert_eq!(screen.cut_on_the_left(), [] as [&str; 0]);
}

#[test]
fn status_processes_show_their_sideways_scroll_bar_in_the_smallest_window() {
    let mut app = app_on_status(SubmenuStatus::Processes);
    assert!(Screen::drawn(&mut app, SMALLEST, draw_page).page_scrolls_sideways());
}

#[test]
fn benchmarks_show_the_scroll_bar_of_their_list_in_a_narrow_window() {
    // The page needs no scroll bar in a window of this height.
    let window = vec2(SMALLEST.x, DEFAULT.y);
    let screen = Screen::drawn(&mut app_on_benchmarks(), window, draw_page);
    assert!(screen.shows_vertical_bar());
}

#[test]
fn benchmarks_show_the_start_of_every_cpu_name_in_the_smallest_window() {
    let screen = Screen::tab(&mut app_on_benchmarks(), SMALLEST);
    assert_eq!(screen.cut_on_the_left(), [] as [&str; 0]);
}

#[test]
fn benchmarks_show_every_column_in_the_default_window() {
    let screen = Screen::tab(&mut app_on_benchmarks(), DEFAULT);
    // The scroll bar of the list.
    assert_eq!(screen.scroll_bars(), 1);
}

// Texts of the checkboxes and buttons of `app` that go past the edge of the page. The window has
// this `width`, and is high enough to show them all.
fn cut_controls(mut app: App, width: f32) -> Vec<String> {
    let screen = Screen::drawn(&mut app, vec2(width, 3000.0), draw_page);
    let mut controls = screen.of_role(Role::CheckBox);
    controls.extend(screen.of_role(Role::Button));
    assert_ne!(controls.len(), 0);
    let cut = screen.cut_of(&controls).into_iter();
    cut.map(str::to_owned).collect()
}

#[test]
fn options_of_a_line_stand_level() {
    let mut app = app_on_settings(SubmenuGupax::Simple);
    let screen = Screen::drawn(&mut app, LARGEST, draw_page);
    let mut tops: Vec<f32> = screen
        .of_role(Role::CheckBox)
        .iter()
        .map(|w| w.2.top())
        .collect();
    tops.sort_by(f32::total_cmp);
    tops.dedup();
    // One line for the processes, and one for the default behaviour.
    assert_eq!(tops.len(), 2);
}

// The number of different places among `edges`.
fn places(edges: impl Iterator<Item = f32>) -> usize {
    let mut edges: Vec<f32> = edges.collect();
    edges.sort_by(f32::total_cmp);
    edges.dedup_by(|next, edge| *next - *edge < 0.1);
    edges.len()
}

// Lines and columns of the default behaviour options in a window of `width`. The boxes of a column
// have the same left edge.
fn default_behaviour_grid(width: f32) -> [usize; 2] {
    let mut app = app_on_settings(SubmenuGupax::Simple);
    let screen = Screen::drawn(&mut app, vec2(width, LARGEST.y), draw_page);
    let names: Vec<String> = AutoStart::ALL.iter().map(|o| o.to_string()).collect();
    let boxes = screen.of_role(Role::CheckBox).into_iter();
    let boxes = boxes.filter(|checkbox| names.contains(&checkbox.1));
    let corners = boxes.map(|checkbox| checkbox.2.min);
    [
        places(corners.clone().map(|corner| corner.y)),
        places(corners.map(|corner| corner.x)),
    ]
}

#[test]
fn options_on_several_lines_line_up_in_columns() {
    let grids = [DEFAULT.x, 900.0, 700.0].map(default_behaviour_grid);
    assert_eq!(grids, [[2, 6], [3, 4], [4, 3]]);
}

#[test]
fn controls_of_the_settings_are_whole_in_the_smallest_window() {
    let simple = app_on_settings(SubmenuGupax::Simple);
    assert_eq!(cut_controls(simple, SMALLEST.x), [] as [&str; 0]);
    let advanced = app_on_settings(SubmenuGupax::Advanced);
    assert_eq!(cut_controls(advanced, SMALLEST.x), [] as [&str; 0]);
}

#[test]
fn controls_of_the_p2pool_pages_are_whole_in_the_smallest_window() {
    let status = app_on_status(SubmenuStatus::P2pool);
    assert_eq!(cut_controls(status, SMALLEST.x), [] as [&str; 0]);
    let advanced = app_on_p2pool(SubmenuP2pool::Advanced);
    assert_eq!(cut_controls(advanced, SMALLEST.x), [] as [&str; 0]);
    let crawler = app_with_found_nodes();
    assert_eq!(cut_controls(crawler, SMALLEST.x), [] as [&str; 0]);
}

#[test]
fn controls_of_the_advanced_tabs_are_whole_in_a_window_of_1000_pixels_at_scale_2() {
    let node = app_on_simple(Tab::Node, false);
    assert_eq!(cut_controls(node, NARROW.x), [] as [&str; 0]);
    let p2pool = app_on_p2pool(SubmenuP2pool::Advanced);
    assert_eq!(cut_controls(p2pool, NARROW.x), [] as [&str; 0]);
    let xmrig = app_on_simple(Tab::Xmrig, false);
    assert_eq!(cut_controls(xmrig, NARROW.x), [] as [&str; 0]);
    let proxy = app_on_simple(Tab::XmrigProxy, false);
    assert_eq!(cut_controls(proxy, NARROW.x), [] as [&str; 0]);
}

fn xvb_texts_cut(mode: XvbModeChoice) -> Vec<String> {
    let mut app = app_on_simple(Tab::Xvb, false);
    app.state.xvb.mode = mode;
    app.state.xvb.manual_xvb_donation_metric = ManualDonationMetric::Kilo;
    app.state.xvb.manual_xvb_slider_amount = 999.999;
    let screen = Screen::drawn(&mut app, vec2(SMALLEST.x, LARGEST.y), draw_page);
    screen.cut().into_iter().map(str::to_owned).collect()
}

#[test]
fn advanced_xvb_tab_is_whole_in_the_smallest_window() {
    assert_eq!(xvb_texts_cut(XvbModeChoice::Auto), [] as [&str; 0]);
}

// Texts shown while the pointer rests at `y` on the XvB tab, stopped, in a window 820 high.
fn xvb_texts_with_pointer_at(y: f32) -> Vec<String> {
    let mut app = app_with_fixed_texts(Tab::Xvb);
    app.state.xvb.simple = true;
    let window = vec2(DEFAULT.x, 820.0);
    texts_with_pointer_at(&mut app, window, pos2(1150.0, y), draw_tab)
}

#[test]
fn hover_text_of_a_stopped_xvb_stays_off_the_bottom_bar() {
    let text = "Algorithm is not running.".to_owned();
    // The pointer is on the visible part of the stopped block, then on the bottom bar that hides
    // the rest of it.
    let shown = [740.0, 790.0].map(|y| xvb_texts_with_pointer_at(y).contains(&text));
    assert_eq!(shown, [true, false]);
}

// Whether the hover text of the disabled start button shows when the pointer is where that button
// is. The window has this `height`, and its bottom bar is scrolled to the end.
fn start_text_shown_in_a_window_of(height: f32) -> bool {
    let mut app = app_with_p2pool_alive();
    let ctx = context();
    ctx.all_styles_mut(|style| style.interaction.tooltip_delay = 0.0);
    let window = vec2(600.0, height);
    let mut draw = |ui: &mut Ui| draw_tab(&mut app, ui);
    let wheel = wheel_at(pos2(20.0, height - 5.0), -1000.0);
    draw_frame(&ctx, window, wheel, &mut draw);
    let tree = draw_later(&ctx, window, &mut draw);
    let mut nodes = tree.nodes.iter().map(|(_, node)| node);
    let start = nodes.find(|node| node.label() == Some("▶")).unwrap();
    let start = start.bounds().unwrap();
    let (x, y) = (start.x0 + start.x1, start.y0 + start.y1);
    let pointer = egui::Event::PointerMoved(pos2(x as f32 / 2.0, y as f32 / 2.0));
    draw_frame(&ctx, window, vec![pointer], &mut draw);
    let tree = draw_later(&ctx, window, draw);
    let mut texts = tree.nodes.iter().filter_map(|(_, node)| node.value());
    texts.any(|text| text == "Start P2pool")
}

#[test]
fn hover_text_of_a_disabled_button_stays_in_the_bottom_bar() {
    // The start button is in view in the first window. In the second one, it is scrolled out.
    let shown = [700.0, 160.0].map(start_text_shown_in_a_window_of);
    assert_eq!(shown, [true, false]);
}

#[test]
fn xvb_statistics_stand_level_in_the_default_window() {
    let screen = Screen::drawn(&mut app_on_simple(Tab::Xvb, true), DEFAULT, draw_page);
    let titles = [
        crate::XVB_FAILURE_FIELD,
        crate::XVB_DONATED_1H_FIELD,
        crate::XVB_DONATED_24H_FIELD,
        crate::XVB_ROUND_TYPE_FIELD,
        crate::XVB_WINNER_FIELD,
    ];
    let tops = titles.map(|title| screen.named(&[title])[0].2.top());
    assert_eq!(tops, [tops[0]; 5]);
    let mining_on = screen.named(&[crate::XVB_MINING_ON_FIELD])[0].2;
    assert!(mining_on.y_range().contains(tops[0]), "{mining_on:?}");
}

#[test]
fn boxes_of_the_xvb_statistics_end_with_the_other_frames() {
    let ends = [700.0, DEFAULT.x, 1900.0].map(|width| {
        let mut app = app_on_simple(Tab::Xvb, false);
        let screen = Screen::drawn(&mut app, vec2(width, LARGEST.y), draw_page);
        let first = screen.named(&[crate::XVB_FAILURE_FIELD])[0].2.top();
        let boxes = screen.frames.iter().filter(|frame| frame.bottom() > first);
        width - boxes.map(|frame| frame.right()).fold(0.0, f32::max)
    });
    assert!(ends.iter().all(|end| (end - 8.0).abs() < 1.0), "{ends:?}");
}

fn pages_of_settings() -> [App; 4] {
    [
        app_on_simple(Tab::Node, false),
        app_on_p2pool(SubmenuP2pool::Advanced),
        app_on_simple(Tab::Xmrig, false),
        app_on_simple(Tab::XmrigProxy, false),
    ]
}

fn columns_of_settings(width: f32) -> [usize; 4] {
    let sections = [
        "Database",
        "Listening addresses",
        "Peers and log",
        "Monero node",
        "Mining",
        "Miners",
        "Pool",
        "HTTP API",
        "Custom start options",
    ];
    pages_of_settings().map(|mut app| {
        let screen = Screen::drawn(&mut app, vec2(width, LARGEST.y), draw_page);
        let labels = screen.of_role(Role::Label).into_iter();
        let titles = labels.filter(|label| sections.contains(&label.1.as_str()));
        places(titles.map(|title| title.2.left()))
    })
}

#[test]
fn settings_of_a_process_stand_side_by_side_while_there_is_room() {
    let columns = [900.0, DEFAULT.x, 1900.0].map(columns_of_settings);
    assert_eq!(columns, [[1; 4], [2; 4], [2; 4]]);
}

fn consoles_beside_the_settings(width: f32) -> [bool; 6] {
    let [node, p2pool, xmrig, proxy] = pages_of_settings();
    let (crawler, xvb) = (
        app_on_p2pool(SubmenuP2pool::Crawler),
        app_on_simple(Tab::Xvb, false),
    );
    [node, p2pool, xmrig, proxy, crawler, xvb].map(|mut app| {
        let screen = Screen::drawn(&mut app, vec2(width, 1400.0), draw_page);
        let console = screen.console();
        let settings = screen.named(&["Database", "Payout", "Pool", "Donation"])[0].2;
        let beside = console.right() < settings.left();
        assert!(!beside || screen.scroll_bars() == 0);
        let frames = screen
            .frames
            .iter()
            .filter(|frame| frame.contains_rect(console));
        let end = frames.map(|frame| frame.bottom()).fold(0.0, f32::max);
        // The frame of the console ends at the margin of the page, which is 8 points.
        assert!(!beside || (1382.0..=1392.0).contains(&end), "{end}");
        beside
    })
}

#[test]
fn console_stands_beside_the_settings_in_a_very_wide_window() {
    let beside = [2300.0, 2400.0, 3840.0].map(consoles_beside_the_settings);
    assert_eq!(beside, [[false; 6], [true; 6], [true; 6]]);
}

#[test]
fn console_beside_the_settings_keeps_its_height_in_the_settings() {
    let mut app = app_on_simple(Tab::Node, false);
    let height = app.state.node.console_height;
    let screen = Screen::drawn(&mut app, vec2(2400.0, 1400.0), draw_page);
    assert_ne!(screen.console().height(), height as f32);
    assert_eq!(app.state.node.console_height, height);
}

// For each page, whether all its settings start below the custom start options.
fn settings_below_the_start_options(width: f32) -> [bool; 4] {
    let settings = [
        "Payout",
        "Database",
        "Listening addresses",
        "Peers and log",
        "Monero node",
        "Mining",
        "Miners",
        "Pool",
        "HTTP API",
    ];
    pages_of_settings().map(|mut app| {
        let screen = Screen::drawn(&mut app, vec2(width, LARGEST.y), draw_page);
        let options = screen.named(&["Reset to Advanced options"])[0].2;
        let settings = screen.named(&settings).into_iter();
        let mut tops = settings.map(|title| title.2.top());
        tops.all(|top| top > options.bottom())
    })
}

#[test]
fn custom_start_options_come_above_the_settings_they_replace() {
    let below = [700.0, DEFAULT.x, 1900.0].map(settings_below_the_start_options);
    assert_eq!(below, [[true; 4]; 3]);
}

fn pages_with_custom_start_options() -> [Screen; 4] {
    pages_of_settings().map(|mut app| {
        let state = &mut app.state;
        state.xmrig.max_threads = 8;
        for options in [
            &mut state.node.arguments,
            &mut state.p2pool.arguments,
            &mut state.xmrig.arguments,
            &mut state.xmrig_proxy.arguments,
        ] {
            options.push_str("--help");
        }
        Screen::drawn(&mut app, vec2(DEFAULT.x, LARGEST.y), draw_page)
    })
}

#[test]
fn custom_start_options_grey_out_the_settings_they_replace() {
    let [node, p2pool, xmrig, proxy] = pages_with_custom_start_options();
    // One setting of each frame.
    let node = node.greyed_out(["Prunned", "RPC IP", "Directory", "Out peers [2-450]"]);
    assert_eq!(node, [true; 4]);
    let p2pool = p2pool.greyed_out(["Chain", "Saved nodes", "Out peers [2-450]"]);
    assert_eq!(p2pool, [true; 3]);
    assert_eq!(xmrig.greyed_out(["Saved pools", "Token"]), [true; 2]);
    let proxy = proxy.greyed_out(["Bind IP", "Saved pools", "Token"]);
    assert_eq!(proxy, [true; 3]);
}

#[test]
fn payout_address_threads_and_redirection_stay_usable_with_custom_start_options() {
    let [_, p2pool, xmrig, proxy] = pages_with_custom_start_options();
    assert_eq!(p2pool.greyed_out(["Monero address"]), [false]);
    assert_eq!(xmrig.greyed_out(["Threads [1-8]"]), [false]);
    let redirection = "Auto Redirect local Xmrig to Xmrig-Proxy";
    assert_eq!(proxy.greyed_out([redirection]), [false]);
}

#[test]
fn every_section_has_one_border() {
    let mut app = app_on_simple(Tab::Xmrig, false);
    let screen = Screen::drawn(&mut app, vec2(DEFAULT.x, LARGEST.y), draw_page);
    let titles = ["Custom start options", "Mining", "Pool", "HTTP API"];
    let borders = titles.map(|title| {
        let title = screen.named(&[title])[0].2;
        let around = |frame: &&Rect| frame.contains_rect(title);
        screen.frames.iter().filter(around).count()
    });
    assert_eq!(borders, [1; 4]);
}

#[test]
fn border_of_a_greyed_out_section_fades_with_it() {
    let mut app = app_on_simple(Tab::Xmrig, false);
    app.state.xmrig.arguments = "--help".to_owned();
    let window = vec2(DEFAULT.x, LARGEST.y);
    let screen = Screen::drawn(&mut app, window, draw_page);
    let (shapes, _) = painted(&mut app, window, draw_page);
    let [used, replaced] = ["Mining", "Pool"].map(|title| {
        let title = screen.named(&[title])[0].2;
        let borders = shapes.iter().filter_map(|shape| match shape {
            Shape::Rect(rect) if !rect.stroke.is_empty() => Some((rect.rect, rect.stroke.color)),
            _ => None,
        });
        let mut around = borders.filter(|border| border.0.contains_rect(title));
        around.next().unwrap().1
    });
    assert_ne!(used, replaced);
}

// How many different left and right edges the settings have on each page: the fields, the lists and
// the rails of the sliders.
fn edges_of_settings(width: f32) -> [[usize; 2]; 4] {
    pages_of_settings().map(|mut app| {
        let screen = Screen::drawn(&mut app, vec2(width, LARGEST.y), draw_page);
        // The settings above these ones take the width of the page.
        let start = screen.named(&["Prunned", "Chain", "Mining", "Miners"])[0]
            .2
            .top();
        let roles = [Role::TextInput, Role::ComboBox, Role::Slider];
        let settings = roles.into_iter().flat_map(|role| screen.of_role(role));
        let settings = settings.map(|setting| setting.2);
        let settings = settings.filter(|place| place.top() > start);
        let settings: Vec<Rect> = settings.collect();
        [
            places(settings.iter().map(|place| place.left())),
            places(settings.iter().map(|place| place.right())),
        ]
    })
}

#[test]
fn settings_of_a_column_have_the_same_edges() {
    // One column, then two.
    let edges = [700.0, DEFAULT.x].map(edges_of_settings);
    assert_eq!(edges, [[[1, 1]; 4], [[2, 2]; 4]]);
}

// The difference between the right edge of the first list and the one of the nearest `button` below
// it.
fn end_of_buttons(mut app: App, width: f32, button: &str) -> f32 {
    let screen = Screen::drawn(&mut app, vec2(width, LARGEST.y), draw_page);
    let list = screen.of_role(Role::ComboBox)[0].2;
    let below = |place: &Rect| place.top() > list.bottom() && place.left() >= list.left();
    let buttons = screen.named(&[button]).into_iter().map(|button| button.2);
    let button = buttons
        .filter(below)
        .min_by(|a, b| a.top().total_cmp(&b.top()));
    (button.unwrap().right() - list.right()).abs()
}

#[test]
fn buttons_of_a_setting_end_where_the_other_settings_end() {
    let differences = [500.0, 611.0, 976.0, 1213.0, DEFAULT.x, 1700.0].map(|width| {
        let mut xvb = app_on_simple(Tab::Xvb, false);
        xvb.state.xvb.mode = XvbModeChoice::ManualDonationLevel;
        let pool = end_of_buttons(app_on_simple(Tab::Xmrig, false), width, "Clear");
        pool.max(end_of_buttons(xvb, width, "Donor Mega"))
    });
    assert!(differences.iter().all(|end| *end < 1.0), "{differences:?}");
}

#[test]
fn names_of_the_settings_start_together() {
    let mut app = app_on_simple(Tab::Xmrig, false);
    let screen = Screen::drawn(&mut app, vec2(DEFAULT.x, LARGEST.y), draw_page);
    let names = [
        "Saved pools",
        "Name",
        "Monero address",
        "Rig ID",
        "Connection",
    ];
    let names = names.map(|name| screen.named(&[name])[0].2.left());
    assert_eq!(places(names.into_iter()), 1);
}

#[test]
fn pool_address_stands_below_the_fields_that_a_saved_pool_holds() {
    let mut app = app_on_simple(Tab::Xmrig, false);
    let screen = Screen::drawn(&mut app, vec2(DEFAULT.x, LARGEST.y), draw_page);
    let [rig, address] = ["Rig ID", "Monero address"].map(|name| screen.named(&[name])[0].2);
    assert!(address.top() > rig.bottom(), "{address:?} {rig:?}");
}

// The space between `name` and the setting on its line, in a window of the default width.
fn space_after(mut app: App, name: &str) -> f32 {
    let screen = Screen::drawn(&mut app, vec2(DEFAULT.x, LARGEST.y), draw_page);
    let mut labels = screen.of_role(Role::Label).into_iter();
    let name = labels.rfind(|label| label.1 == name).unwrap().2;
    let roles = [Role::TextInput, Role::ComboBox, Role::Slider];
    let settings = roles.into_iter().flat_map(|role| screen.of_role(role));
    let settings = settings.map(|setting| setting.2);
    let line = settings.filter(|place| place.y_range().contains(name.center().y));
    let spaces = line.map(|place| place.left() - name.right());
    spaces
        .filter(|space| *space > 0.0)
        .fold(f32::INFINITY, f32::min)
}

#[test]
fn longest_name_of_each_column_ends_one_space_before_its_setting() {
    let settings = || app_on_settings(SubmenuGupax::Advanced);
    let node = || app_on_simple(Tab::Node, false);
    let spaces = [
        space_after(settings(), "P2pool"),
        space_after(settings(), "Height [480-2160]"),
        space_after(node(), "Directory"),
        space_after(node(), "Out peers [2-450]"),
    ];
    // The width kept for a name is rounded up.
    assert!(
        spaces.iter().all(|space| (8.0..9.1).contains(space)),
        "{spaces:?}"
    );
}

#[test]
fn ip_of_a_process_is_whole_at_every_width() {
    let widths = [320.0, 480.0, 500.0, 640.0, 976.0, 1100.0, 1212.0, 1280.0].map(|width| {
        let mut app = app_on_simple(Tab::Xmrig, false);
        app.state.xmrig.api_ip = "192.168.100.100".to_owned();
        let screen = Screen::drawn(&mut app, vec2(width, LARGEST.y), draw_page);
        let fields = screen.of_role(Role::TextInput).into_iter();
        let mut fields = fields.filter(|field| field.1 == "192.168.100.100");
        fields.next().unwrap().2.width()
    });
    // Its 15 characters take 145 points, and the margins of the field 8.
    assert!(widths.iter().all(|width| *width >= 153.0), "{widths:?}");
}

#[test]
fn frames_of_the_columns_end_together() {
    let ends = pages_of_settings().map(|mut app| {
        let screen = Screen::drawn(&mut app, vec2(1900.0, LARGEST.y), draw_page);
        // The other frames are as wide as the page.
        let frames = screen.frames.iter().filter(|frame| frame.width() < 1000.0);
        let last = frames.clone().map(|frame| frame.bottom());
        let last = last.fold(0.0, f32::max);
        let ending = frames.filter(|frame| (frame.bottom() - last).abs() < 0.1);
        places(ending.map(|frame| frame.left()))
    });
    assert_eq!(ends, [2; 4]);
}

fn columns_of_xvb(width: f32) -> usize {
    let mut app = app_on_simple(Tab::Xvb, false);
    let screen = Screen::drawn(&mut app, vec2(width, LARGEST.y), draw_page);
    let titles = screen.named(&["Donation", "Algorithm"]).into_iter();
    places(titles.map(|title| title.2.left()))
}

#[test]
fn labels_stand_level_with_their_settings() {
    let mut app = app_on_simple(Tab::Xvb, false);
    app.state.xvb.mode = XvbModeChoice::ManualXvb;
    let screen = Screen::drawn(&mut app, DEFAULT, draw_page);
    let middle = |name| screen.named(&[name])[0].2.center().y;
    let gaps = [("Mode", "Manual Xvb"), ("Unit", "Hash")];
    let gaps = gaps.map(|(label, setting)| (middle(label) - middle(setting)).abs().round());
    assert_eq!(gaps, [0.0; 2]);
}

// The number of settings that a screen reader announces without a name.
fn settings_without_a_name(mut app: App) -> usize {
    let page = draw_frame(&context(), vec2(DEFAULT.x, LARGEST.y), vec![], |ui| {
        draw_page(&mut app, ui)
    });
    let settings = [
        Role::TextInput,
        Role::MultilineTextInput,
        Role::ComboBox,
        Role::Slider,
    ];
    let nodes = page.nodes.iter().map(|(_, node)| node);
    let settings = nodes.filter(|node| settings.contains(&node.role()));
    let unnamed = settings.filter(|node| node.label().is_none() && node.labelled_by().is_empty());
    unnamed.count()
}

#[test]
fn settings_have_a_name_for_a_screen_reader() {
    let mut xvb = app_on_simple(Tab::Xvb, false);
    xvb.state.xvb.mode = XvbModeChoice::ManualXvb;
    let others = [
        app_on_p2pool(SubmenuP2pool::Crawler),
        app_on_settings(SubmenuGupax::Advanced),
        xvb,
    ];
    assert_eq!(others.map(settings_without_a_name), [0; 3]);
    // The field of the commands under the console has a hint and no name.
    assert_eq!(pages_of_settings().map(settings_without_a_name), [1; 4]);
}

#[test]
fn settings_of_xvb_stand_side_by_side_while_there_is_room() {
    let columns = [900.0, DEFAULT.x, 1900.0].map(columns_of_xvb);
    assert_eq!(columns, [1, 2, 2]);
}

#[test]
fn manual_xvb_mode_is_whole_in_the_smallest_window() {
    assert_eq!(xvb_texts_cut(XvbModeChoice::ManualXvb), [] as [&str; 0]);
}

#[test]
fn manual_donation_level_mode_is_whole_in_the_smallest_window() {
    let cut = xvb_texts_cut(XvbModeChoice::ManualDonationLevel);
    assert_eq!(cut, [] as [&str; 0]);
}

#[test]
fn dragged_amount_of_a_manual_donation_applies_at_once() {
    let mut app = app_on_simple(Tab::Xvb, false);
    app.state.xvb.mode = XvbModeChoice::ManualXvb;
    let screen = Screen::drawn(&mut app, DEFAULT, draw_page);
    let sliders = screen.of_role(Role::Slider).into_iter();
    // The other sliders are in the column on the right.
    let amount = sliders.min_by(|a, b| a.2.left().total_cmp(&b.2.left()));
    let slider = amount.unwrap().2;
    drag(&mut app, slider.center(), vec2(50.0, 0.0), draw_page);
    let amount = app.state.xvb.manual_xvb_slider_amount;
    assert!(amount > 0.0, "{slider:?}");
    let mode = XvbMode::ManualXvb(amount);
    assert_eq!(app.xvb_api.lock().unwrap().runtime_mode, mode);
}

// The API IP of XMRig after the user went to its empty field in a window 700 wide, and typed "1" in
// a window of each of `widths`.
fn ip_typed_in_windows(widths: &[f32]) -> String {
    let mut app = app_on_simple(Tab::Xmrig, false);
    app.state.xmrig.api_ip = String::new();
    app.state.xmrig.token = "token".to_owned();
    let ctx = context();
    let mut draw = |width: f32, events| {
        draw_frame(&ctx, vec2(width, 3000.0), events, |ui| {
            draw_page(&mut app, ui)
        })
    };
    let tree = draw(700.0, vec![]);
    let nodes = tree.nodes.iter();
    let fields = nodes.filter(|(_, node)| node.role() == Role::TextInput);
    let mut fields = fields.map(|(id, node)| (*id, node.value(), node.bounds().unwrap().y0));
    let token = fields
        .clone()
        .find(|field| field.1 == Some("token"))
        .unwrap();
    // The IP is two lines above the token.
    let ip = fields.find(|field| (80.0..90.0).contains(&(token.2 - field.2)));
    draw(700.0, vec![node_event(Action::Focus, ip.unwrap().0)]);
    let one = || vec![egui::Event::Text("1".to_owned())];
    widths.iter().for_each(|width| drop(draw(*width, one())));
    app.state.xmrig.api_ip
}

#[test]
fn field_keeps_the_focus_when_the_layout_of_its_page_changes() {
    let widths = [700.0, 500.0, 700.0, DEFAULT.x, 1900.0, 2500.0, 700.0];
    assert_eq!(ip_typed_in_windows(&widths), "1".repeat(widths.len()));
}

fn hover_text_of_the_pool_address(address: &str, start_options: &str) -> Vec<String> {
    let mut app = app_on_simple(Tab::Xmrig, false);
    app.state.xmrig.address = address.to_owned();
    app.state.xmrig.arguments = start_options.to_owned();
    let window = vec2(DEFAULT.x, LARGEST.y);
    let screen = Screen::drawn(&mut app, window, draw_page);
    let mut fields = screen.of_role(Role::TextInput).into_iter();
    let field = fields.find(|field| field.1 == address).unwrap().2;
    texts_with_pointer_at(&mut app, window, field.center(), draw_page)
}

#[test]
fn value_too_long_for_its_field_is_whole_in_its_hover_text() {
    let address = "4".repeat(95);
    // Start options grey the field out.
    let whole = ["", "--help"]
        .map(|options| hover_text_of_the_pool_address(&address, options).contains(&address));
    assert_eq!(whole, [true; 2]);
    let short = "4".repeat(5);
    assert!(!hover_text_of_the_pool_address(&short, "").contains(&short));
}

// Whether the hover text of the closed list of pools repeats the name of the selected pool, which is
// as long as a name can be.
fn list_repeats_its_name(width: f32, start_options: &str) -> bool {
    let name = "a".repeat(30);
    let mut app = app_on_simple(Tab::Xmrig, false);
    app.state.xmrig.arguments = start_options.to_owned();
    app.pool_vec[0].0 = name.clone();
    app.state.xmrig.selected_pool.name = name.clone();
    let window = vec2(width, LARGEST.y);
    let screen = Screen::drawn(&mut app, window, draw_page);
    let list = screen.of_role(Role::ComboBox)[0].2.center();
    let texts = texts_with_pointer_at(&mut app, window, list, draw_page);
    texts.contains(&format!("1. {name}"))
}

#[test]
fn name_too_long_for_its_list_is_whole_in_its_hover_text() {
    // In a window 1220 wide, the list has room for about 30 characters.
    let repeated = ["", "--help"].map(|options| list_repeats_its_name(1220.0, options));
    assert_eq!(repeated, [true; 2]);
    assert!(!list_repeats_its_name(DEFAULT.x, ""));
}

#[test]
fn text_of_the_pool_xvb_mines_on_explains_itself_on_hover() {
    let mut app = app_on_simple(Tab::Xvb, true);
    app.xvb.lock().unwrap().state = ProcessState::Alive;
    app.xvb_api.lock().unwrap().stats_priv.msg_indicator = "Explanation".to_owned();
    let screen = Screen::drawn(&mut app, DEFAULT, draw_page);
    let text = screen.named(&[crate::XVB_MINING_ON_FIELD])[0].2.center();
    let texts = texts_with_pointer_at(&mut app, DEFAULT, text, draw_page);
    assert!(texts.contains(&"Explanation".to_owned()));
}

#[test]
fn round_of_xvb_is_disabled_without_a_share() {
    let mut app = app_on_simple(Tab::Xvb, true);
    app.xvb.lock().unwrap().state = ProcessState::Alive;
    let screen = Screen::drawn(&mut app, DEFAULT, draw_page);
    let round = crate::XVB_ROUND_TYPE_FIELD.to_owned();
    let winner = crate::XVB_WINNER_FIELD.to_owned();
    let disabled = [round, winner].map(|field| screen.disabled.contains(&field));
    assert_eq!(disabled, [true, false]);
}

fn xvb_mode_after_mega(mode: XvbModeChoice) -> XvbMode {
    let mut app = app_on_simple(Tab::Xvb, false);
    app.state.xvb.mode = mode;
    app.state.xvb.manual_xvb_slider_amount = 1.0;
    app.state.xvb.manual_p2pool_slider_amount = 2.0;
    click(&mut app, "Mega", draw_page);
    app.xvb_api.lock().unwrap().runtime_mode.clone()
}

#[test]
fn unit_of_a_manual_donation_applies_at_once_to_its_own_amount() {
    let modes = [XvbModeChoice::ManualXvb, XvbModeChoice::ManualP2pool].map(xvb_mode_after_mega);
    let expected = [
        XvbMode::ManualXvb(1_000_000.0),
        XvbMode::ManualP2pool(2_000_000.0),
    ];
    assert_eq!(modes, expected);
}

#[test]
fn amount_of_a_manual_donation_names_the_pool_that_gets_it() {
    let names = [XvbModeChoice::ManualXvb, XvbModeChoice::ManualP2pool].map(|mode| {
        let mut app = app_on_simple(Tab::Xvb, false);
        app.state.xvb.mode = mode;
        let screen = Screen::drawn(&mut app, DEFAULT, draw_page);
        ["For XvB", "For P2Pool"].map(|name| screen.widgets.iter().any(|w| w.1.starts_with(name)))
    });
    assert_eq!(names, [[true, false], [false, true]]);
}

#[test]
fn settings_of_a_manual_donation_keep_their_place_with_every_unit() {
    use ManualDonationMetric::{Hash, Kilo, Mega};
    let lefts = [Hash, Kilo, Mega].map(|unit| {
        let mut app = app_on_simple(Tab::Xvb, false);
        app.state.xvb.mode = XvbModeChoice::ManualP2pool;
        app.state.xvb.manual_p2pool_donation_metric = unit;
        let screen = Screen::drawn(&mut app, DEFAULT, draw_page);
        screen.of_role(Role::ComboBox)[0].2.left()
    });
    assert_eq!(lefts, [lefts[0]; 3]);
}

fn p2pool_buffer_greyed_out(mode: XvbModeChoice) -> [bool; 1] {
    let mut app = app_on_simple(Tab::Xvb, false);
    app.state.xvb.mode = mode;
    Screen::drawn(&mut app, DEFAULT, draw_page).greyed_out(["P2Pool buffer"])
}

#[test]
fn p2pool_buffer_is_greyed_out_in_the_manual_modes() {
    use XvbModeChoice::{Auto, Hero, ManualDonationLevel, ManualP2pool, ManualXvb};
    let automatic = [Auto, Hero].map(p2pool_buffer_greyed_out);
    let manual = [ManualXvb, ManualP2pool, ManualDonationLevel].map(p2pool_buffer_greyed_out);
    assert_eq!((automatic, manual), ([[false]; 2], [[true]; 3]));
}

#[test]
fn settings_of_the_xvb_algorithm_apply_at_once() {
    let mut app = app_on_simple(Tab::Xvb, false);
    let screen = Screen::drawn(&mut app, DEFAULT, draw_page);
    let mut sliders = screen.of_role(Role::Slider);
    sliders.sort_by(|a, b| a.2.top().total_cmp(&b.2.top()));
    let [buffer, timeframe] = [0, 1].map(|nr| sliders[nr].2.center());
    drag(&mut app, buffer, vec2(-50.0, 0.0), draw_page);
    drag(&mut app, timeframe, vec2(50.0, 0.0), draw_page);
    click(&mut app, "Watch P2Pool Sidechain HR", draw_page);
    let running = app.xvb_api.lock().unwrap().algo_config.clone();
    assert_eq!(running, app.state.xvb.algo_config);
    // They begin at 25 %, 5 minutes and off.
    assert!(running.p2pool_buffer < 25, "{running:?}");
    assert!(running.timeframe.as_secs() > 300, "{running:?}");
    assert!(running.p2pool_watch_sidechain);
}

#[test]
fn xvb_statistics_fit_the_width_of_the_smallest_window() {
    let window = vec2(SMALLEST.x, LARGEST.y);
    let screen = Screen::drawn(&mut app_on_simple(Tab::Xvb, true), window, draw_page);
    assert!(!screen.page_scrolls_sideways());
}

#[test]
fn slider_of_a_manual_donation_stays_short_in_a_large_window() {
    let mut app = app_on_simple(Tab::Xvb, false);
    app.state.xvb.mode = XvbModeChoice::ManualXvb;
    // In a larger window, the console takes the room of the settings.
    let screen = Screen::drawn(&mut app, vec2(2300.0, LARGEST.y), draw_page);
    let sliders = screen.of_role(Role::Slider).into_iter();
    let longest = sliders.map(|slider| slider.2.width()).fold(0.0, f32::max);
    let most = crate::app::panels::sections::MAX_SETTING_WIDTH;
    assert!(longest <= most, "{longest}");
}

#[test]
fn donation_levels_line_up_on_two_lines() {
    let mut app = app_on_simple(Tab::Xvb, false);
    app.state.xvb.mode = XvbModeChoice::ManualDonationLevel;
    let screen = Screen::drawn(&mut app, DEFAULT, draw_page);
    let levels = screen.named(&["Donor", "Donor VIP", "Donor Whale", "Donor Mega"]);
    let corners = levels.iter().map(|level| level.2.min);
    let lines = places(corners.clone().map(|corner| corner.y));
    assert_eq!([lines, places(corners.map(|corner| corner.x))], [2, 2]);
}

#[test]
fn donation_level_applies_at_once() {
    let mut app = app_on_simple(Tab::Xvb, false);
    app.state.xvb.mode = XvbModeChoice::ManualDonationLevel;
    click(&mut app, "Donor Whale", draw_page);
    let whale = XvbMode::ManualDonationLevel(ManualDonationLevel::DonorWhale);
    assert_eq!(app.xvb_api.lock().unwrap().runtime_mode, whale);
}

#[test]
fn notification_option_applies_at_once() {
    let mut app = app_on_settings(SubmenuGupax::Advanced);
    app.state.gupax.notifications = vec![Notification::FailedService];
    click(&mut app, "Payout", draw_page);
    let both = [Notification::Payout, Notification::FailedService];
    assert_eq!(app.state.gupax.notifications, both);
    assert_eq!(app.notifications_api.lock().unwrap().notifications, both);
}

#[test]
fn unchecked_notification_option_applies_at_once() {
    let mut app = app_on_settings(SubmenuGupax::Advanced);
    app.state.gupax.notifications = vec![Notification::Payout, Notification::FailedService];
    click(&mut app, "Payout", draw_page);
    let left = [Notification::FailedService];
    assert_eq!(app.state.gupax.notifications, left);
    assert_eq!(app.notifications_api.lock().unwrap().notifications, left);
}

#[test]
fn close_to_tray_option_answers_the_question_about_the_tray() {
    let mut app = app_on_settings(SubmenuGupax::Simple);
    app.state.gupax.auto.hide_to_tray = false;
    app.state.gupax.asked_close_to_tray = false;
    click(&mut app, "Close to tray", draw_page);
    assert!(app.state.gupax.auto.hide_to_tray);
    assert!(app.state.gupax.asked_close_to_tray);
}

#[test]
fn unchecked_process_leaves_the_tabs() {
    let mut app = app_on_settings(SubmenuGupax::Simple);
    app.state.gupax.show_processes = vec![ProcessName::Node, ProcessName::P2pool];
    click(&mut app, &ProcessName::P2pool.to_string(), draw_page);
    assert_eq!(app.state.gupax.show_processes, [ProcessName::Node]);
}

#[test]
fn lock_button_locks_the_ratio_of_the_window() {
    let mut app = app_on_settings(SubmenuGupax::Advanced);
    app.state.gupax.ratio = Ratio::None;
    click(&mut app, "Lock to height", draw_page);
    assert!(app.state.gupax.ratio == Ratio::Height);
}

#[test]
fn set_button_applies_the_scale() {
    let mut app = app_on_settings(SubmenuGupax::Advanced);
    app.must_resize = false;
    click(&mut app, "Set", draw_page);
    assert!(app.must_resize);
}

// The lines of the settings that change after a click on `name` in the page of `app`.
fn settings_changed_by(app: App, name: &str) -> Vec<String> {
    settings_changed_in(draw_page, app, name)
}

// The same for a click in `panels`.
fn settings_changed_in(panels: fn(&mut App, &mut Ui), mut app: App, name: &str) -> Vec<String> {
    let before = app.state.to_string().unwrap();
    click(&mut app, name, panels);
    let after = app.state.to_string().unwrap();
    let lines = before.lines().zip(after.lines());
    let changed = lines.filter(|(before, after)| before != after);
    changed.map(|(_, after)| after.to_owned()).collect()
}

// The setting that each of the options `names` changes.
fn settings_of<const N: usize>(app: fn() -> App, names: [&str; N]) -> [String; N] {
    names.map(|name| {
        let changed = settings_changed_by(app(), name).join(", ");
        changed.replace(" = true", "").replace(" = false", "")
    })
}

#[test]
fn options_of_the_node_change_their_own_setting() {
    let names = [
        "Prunned",
        "DNS blocklist",
        "Ban list",
        "DNS checkpoint",
        "Full memory",
    ];
    let settings = [
        "pruned",
        "dns_blocklist",
        "ban_list",
        "disable_dns_checkpoint",
        "full_memory",
    ];
    let app = || app_on_simple(Tab::Node, false);
    assert_eq!(settings_of(app, names), settings);
}

#[test]
fn options_of_the_crawler_change_their_own_setting() {
    let names = ["Auto-ping", "Backup host", "Auto-Switch to Local Node"];
    let settings = ["auto_ping", "backup_host", "prefer_local_node"];
    let app = || app_on_p2pool(SubmenuP2pool::Crawler);
    assert_eq!(settings_of(app, names), settings);
}

#[test]
fn tls_options_change_their_own_setting() {
    let names = ["TLS", "Keepalive"];
    let xmrig = || app_on_simple(Tab::Xmrig, false);
    let proxy = || app_on_simple(Tab::XmrigProxy, false);
    let settings = [xmrig, proxy].map(|app| settings_of(app, names));
    assert_eq!(settings, [["tls", "keepalive"]; 2]);
}

#[test]
fn subaddress_of_p2pool_is_only_on_its_advanced_page() {
    let shown = [SubmenuP2pool::Simple, SubmenuP2pool::Advanced].map(|submenu| {
        let screen = Screen::drawn(&mut app_on_p2pool(submenu), DEFAULT, draw_page);
        !screen.named(&["Subaddress"]).is_empty()
    });
    assert_eq!(shown, [false, true]);
}

#[test]
fn checkboxes_react_to_a_click_on_the_free_space_around_them() {
    let mut app = app_on_settings(SubmenuGupax::Simple);
    let screen = Screen::drawn(&mut app, DEFAULT, draw_page);
    let [node, p2pool] = ["Node", "P2pool"].map(|name| {
        let mut boxes = screen.of_role(Role::CheckBox).into_iter();
        boxes.find(|checkbox| checkbox.1 == name).unwrap().2
    });
    // The separator and the space on its two sides.
    let between = p2pool.left() - node.right();
    assert!((21.0..23.0).contains(&between), "{node:?} {p2pool:?}");
}

#[test]
fn tls_options_share_one_line_in_the_default_window() {
    let options = ["TLS", "Keepalive"];
    let shown = [Tab::Xmrig, Tab::XmrigProxy].map(|tab| {
        let window = vec2(DEFAULT.x, LARGEST.y);
        let screen = Screen::drawn(&mut app_on_simple(tab, false), window, draw_page);
        let found = screen.named(&options).len();
        let cut = screen.cut_among(&options).len();
        (found, screen.lines_of(&options), cut)
    });
    assert_eq!(shown, [(2, 1, 0); 2]);
}

// The numbers of the sliders of `app`, from the top of its page.
fn slider_numbers(mut app: App) -> Vec<String> {
    let crawler = &mut app.state.p2pool.crawl_settings;
    crawler.max_ping_fast = 11;
    crawler.nb_nodes_fast = 2;
    crawler.nb_nodes_medium = 3;
    crawler.timeout = 44;
    app.state.node.out_peers = 11;
    app.state.node.in_peers = 22;
    app.state.node.log_level = 3;
    app.state.p2pool.out_peers = 11;
    app.state.p2pool.in_peers = 22;
    app.state.p2pool.log_level = 3;
    let screen = Screen::drawn(&mut app, DEFAULT, draw_page);
    let mut numbers = screen.of_role(Role::SpinButton);
    numbers.sort_by(|a, b| a.2.top().total_cmp(&b.2.top()));
    numbers.into_iter().map(|number| number.1.clone()).collect()
}

#[test]
fn peers_sliders_show_their_own_setting() {
    let node = app_on_simple(Tab::Node, false);
    let p2pool = app_on_p2pool(SubmenuP2pool::Advanced);
    assert_eq!([node, p2pool].map(slider_numbers), [["11", "22", "3"]; 2]);
}

#[test]
fn crawler_sliders_show_their_own_setting() {
    let app = app_on_p2pool(SubmenuP2pool::Crawler);
    assert_eq!(slider_numbers(app), ["11ms", "2", "3", "44s"]);
}

#[test]
fn chain_button_changes_the_chain_of_p2pool() {
    let app = || app_on_p2pool(SubmenuP2pool::Advanced);
    let chains = ["Main", "Mini"].map(|name| settings_changed_by(app(), name));
    assert_eq!(chains, [["chain = \"Main\""], ["chain = \"Mini\""]]);
}

#[test]
fn payout_button_changes_the_order_of_the_payouts() {
    let app = app_on_status(SubmenuStatus::P2pool);
    let changed = settings_changed_by(app, "Biggest");
    assert_eq!(changed, ["payout_view = \"Biggest\""]);
}

#[test]
fn hashrate_buttons_choose_between_the_manual_and_the_automatic_hashrate() {
    let changed = [(false, "Manual"), (true, "Automatic")].map(|(manual, name)| {
        let mut app = app_on_status(SubmenuStatus::P2pool);
        app.state.status.manual_hash = manual;
        settings_changed_by(app, name)
    });
    assert_eq!(changed, [["manual_hash = true"], ["manual_hash = false"]]);
}

#[test]
fn unit_button_changes_the_unit_of_the_manual_hashrate() {
    let mut app = app_on_status(SubmenuStatus::P2pool);
    app.state.status.manual_hash = true;
    assert_eq!(settings_changed_by(app, "Mega"), ["hash_metric = \"Mega\""]);
}

#[test]
fn clicked_default_behaviour_is_unticked() {
    let mut app = app_on_settings(SubmenuGupax::Simple);
    app.state.gupax.auto.ask_before_quit = true;
    assert_eq!(
        settings_changed_by(app, "Confirm quit"),
        ["ask_before_quit = false"]
    );
}

fn xmrig_path_mark(path: &str) -> String {
    let mut app = app_on_settings(SubmenuGupax::Advanced);
    app.state.gupax.xmrig_path = path.to_owned();
    let screen = Screen::drawn(&mut app, DEFAULT, draw_page);
    let mut labels = screen.of_role(Role::Label).into_iter();
    let line = labels.find(|label| label.1 == "XMRig").unwrap().2.y_range();
    let mut marks = screen.named(&["➖", "❌", "✔"]).into_iter();
    let mark = marks.find(|mark| line.contains(mark.2.center().y));
    mark.unwrap().1.to_owned()
}

#[test]
fn path_of_a_binary_shows_whether_it_can_run() {
    let dir = tempfile::tempdir().unwrap();
    let xmrig = dir.path().join(ProcessName::Xmrig.binary_name());
    let other = dir.path().join("other");
    std::fs::write(&xmrig, "").unwrap();
    std::fs::write(&other, "").unwrap();
    #[cfg(unix)]
    crate::disk::set_unix_750_perms(&xmrig).unwrap();
    let paths = [
        "",
        "missing",
        other.to_str().unwrap(),
        xmrig.to_str().unwrap(),
    ];
    assert_eq!(paths.map(xmrig_path_mark), ["➖", "❌", "❌", "✔"]);
}

fn columns_of_advanced_settings(width: f32) -> usize {
    let mut app = app_on_settings(SubmenuGupax::Advanced);
    let screen = Screen::drawn(&mut app, vec2(width, LARGEST.y), draw_page);
    let titles = [
        "Node/P2Pool/XMRig/XMRig-Proxy PATHs",
        "Width/Height/Scaling Adjustment",
        "Notifications",
        "[WGPU]/[GLOW] Renderer",
    ];
    let titles = screen.named(&titles).into_iter();
    places(titles.map(|title| title.2.left()))
}

#[test]
fn advanced_settings_stand_side_by_side_while_there_is_room() {
    let columns = [900.0, DEFAULT.x, 1900.0].map(columns_of_advanced_settings);
    assert_eq!(columns, [1, 2, 2]);
}

#[test]
fn help_of_the_visible_processes_shows_on_their_title_and_checkboxes() {
    let mut app = app_on_settings(SubmenuGupax::Simple);
    let screen = Screen::drawn(&mut app, DEFAULT, draw_page);
    let shown = ["Visible Processes", "Node"].map(|name| {
        let at = screen.named(&[name])[0].2.center();
        let texts = texts_with_pointer_at(&mut app, DEFAULT, at, draw_page);
        texts.iter().any(|text| text.starts_with("Show(checked)"))
    });
    assert_eq!(shown, [true; 2]);
}

fn hover_text_of_the_xmrig_path(path: &str) -> String {
    let mut app = app_on_settings(SubmenuGupax::Advanced);
    app.state.gupax.xmrig_path = path.to_owned();
    let window = vec2(DEFAULT.x, LARGEST.y);
    let screen = Screen::drawn(&mut app, window, draw_page);
    let mut fields = screen.of_role(Role::TextInput).into_iter();
    let field = fields.find(|field| field.1 == path).unwrap().2;
    texts_with_pointer_at(&mut app, window, field.center(), draw_page).join("\n")
}

#[test]
fn field_of_a_path_that_cannot_be_used_says_why() {
    let xmrig = ProcessName::Xmrig;
    let missing = hover_text_of_the_xmrig_path("missing");
    assert!(missing.contains(xmrig.msg_binary_path_not_file()));
    assert!(missing.contains(xmrig.msg_path_edit()));
    let empty = hover_text_of_the_xmrig_path("");
    assert!(empty.contains(xmrig.msg_binary_path_empty()));
}

#[test]
fn frames_of_a_page_have_the_same_edges() {
    let edges = [901.0, 1281.0, 1901.0].map(|width| {
        let mut app = app_on_p2pool(SubmenuP2pool::Advanced);
        let screen = Screen::drawn(&mut app, vec2(width, LARGEST.y), draw_page);
        let console = screen.console();
        let frames = screen
            .frames
            .iter()
            .filter(|frame| frame.top() > console.bottom());
        let left = frames.clone().map(|frame| frame.left());
        let right = frames.map(|frame| frame.right());
        [
            left.fold(width, f32::min),
            width - right.fold(0.0, f32::max),
        ]
    });
    assert_eq!(edges, [[8.0; 2]; 3]);
}

#[test]
fn frames_of_a_row_begin_on_the_same_line() {
    let rows = [
        (
            app_on_simple(Tab::Node, false),
            ["Database", "Peers and log"],
        ),
        (
            app_on_settings(SubmenuGupax::Advanced),
            ["Notifications", "[WGPU]/[GLOW] Renderer"],
        ),
    ];
    let tops = rows.map(|(mut app, titles)| {
        let screen = Screen::drawn(&mut app, vec2(DEFAULT.x, LARGEST.y), draw_page);
        places(
            titles
                .map(|title| screen.named(&[title])[0].2.top())
                .into_iter(),
        )
    });
    assert_eq!(tops, [1, 1]);
}

#[test]
fn default_tab_button_changes_the_settings() {
    let mut app = app_on_settings(SubmenuGupax::Advanced);
    app.state.gupax.tab = Tab::About;
    click(&mut app, "Status", draw_page);
    assert_eq!(app.state.gupax.tab, Tab::Status);
}

#[test]
fn simple_settings_are_reachable_on_a_1366x768_screen_at_scale_2() {
    let mut app = app_on_settings(SubmenuGupax::Simple);
    let screen = Screen::tab(&mut app, MAXIMIZED_1366X768_AT_SCALE_2);
    assert_eq!(screen.out_of_reach(), (0, 0));
}

#[test]
fn simple_p2pool_tab_is_reachable_on_a_1366x768_screen_at_scale_2() {
    let mut app = app_on_p2pool(SubmenuP2pool::Simple);
    let screen = Screen::tab(&mut app, MAXIMIZED_1366X768_AT_SCALE_2);
    assert_eq!(screen.out_of_reach(), (0, 0));
}

#[test]
fn simple_p2pool_tab_is_reachable_in_the_smallest_window_at_scale_2() {
    let mut app = app_on_p2pool(SubmenuP2pool::Simple);
    let screen = Screen::tab(&mut app, SMALLEST_AT_SCALE_2);
    assert_eq!(screen.out_of_reach(), (0, 0));
}

// The options of the P2Pool crawler in a window of `width`, high enough to show them.
fn crawler_options(width: f32) -> Screen {
    let mut app = app_on_p2pool(SubmenuP2pool::Crawler);
    Screen::tab(&mut app, vec2(width, 1600.0))
}

#[test]
fn p2pool_crawler_options_stand_between_separators_in_a_window_of_the_default_width() {
    assert_eq!(crawler_options(DEFAULT.x).separators_after("Auto-ping"), 2);
}

const CRAWLER_OPTIONS: [&str; 3] = ["Auto-ping", "Backup host", "Auto-Switch to Local Node"];

#[test]
fn p2pool_crawler_options_are_whole_in_a_window_of_the_smallest_width() {
    let screen = crawler_options(SMALLEST.x);
    assert_eq!(screen.named(&CRAWLER_OPTIONS).len(), 3);
    assert_eq!(screen.cut_among(&CRAWLER_OPTIONS), [] as [&str; 0]);
}

#[test]
fn p2pool_crawler_options_share_one_line_as_soon_as_they_fit_it() {
    let lines = [630.0, 640.0].map(|width| crawler_options(width).lines_of(&CRAWLER_OPTIONS));
    assert_eq!(lines, [2, 1]);
}

// The number of lines that the button of the proxy check and its result take: for a port that is
// not reachable, then for a reachable one.
fn lines_of_the_proxy_check(width: f32) -> [usize; 2] {
    let results = [
        "Proxy port is not reachable from outside the local network",
        "Proxy port is reachable from outside the local network",
    ];
    [false, true].map(|reachable| {
        let mut app = app_on_simple(Tab::XmrigProxy, false);
        app.xmrig_proxy.lock().unwrap().state = ProcessState::Alive;
        *app.proxy_port_reachable.lock().unwrap() = reachable;
        let screen = Screen::drawn(&mut app, vec2(width, LARGEST.y), draw_page);
        assert!(!screen.page_scrolls_sideways());
        let button = "check if XMRig-Proxy is accessible outside of the local network";
        screen.lines_of(&[button, results[usize::from(reachable)]])
    })
}

#[test]
fn result_of_the_proxy_check_stands_beside_its_button_while_there_is_room() {
    let lines = [DEFAULT.x, SMALLEST.x].map(lines_of_the_proxy_check);
    assert_eq!(lines, [[1; 2], [2; 2]]);
}

#[test]
fn result_of_the_proxy_check_stays_on_its_line_when_it_changes() {
    // Only the shorter result has room beside the button.
    assert_eq!(lines_of_the_proxy_check(1200.0), [2; 2]);
}

// The number of lines that the local node option and the button of the crawler take in the Simple
// settings of P2Pool: before a search, then during one.
fn lines_of_the_node_choice(width: f32) -> [usize; 2] {
    let buttons = [
        "Find P2Pool compatible Nodes",
        "Stop finding P2Pool compatible Nodes",
    ];
    [false, true].map(|crawling| {
        let mut app = app_on_p2pool(SubmenuP2pool::Simple);
        app.crawler.lock().unwrap().crawling = crawling;
        let screen = Screen::drawn(&mut app, vec2(width, LARGEST.y), draw_page);
        screen.lines_of(&["Start with a local node", buttons[usize::from(crawling)]])
    })
}

#[test]
fn button_that_finds_nodes_stands_beside_the_local_node_option_while_there_is_room() {
    let lines = [DEFAULT.x, SMALLEST.x].map(lines_of_the_node_choice);
    assert_eq!(lines, [[1; 2], [2; 2]]);
}

// The P2Pool crawler once the nodes 10.0.0.1, 10.0.0.2 and 10.0.0.3 answered a ping, with the
// second selected.
fn app_with_found_nodes() -> App {
    let mut app = app_on_p2pool(SubmenuP2pool::Crawler);
    let nodes = [1, 2, 3].map(|nr| RemoteNode {
        ip: [10, 0, 0, nr].into(),
        rpc: 18081,
        zmq: 18083,
        ms: 0,
    });
    app.state.p2pool.selected_remote_node = Some(nodes[1].clone());
    app.ping.lock().unwrap().nodes.extend(nodes);
    app.ping.lock().unwrap().pinged = true;
    app
}

const NODE_BUTTONS: [&str; 5] = [
    "Select random node",
    "Select fastest node",
    "Ping remote nodes",
    "⬅ Last",
    "Next ➡",
];

// The found nodes in a window of `width`, high enough to show their buttons.
fn found_nodes(width: f32) -> Screen {
    Screen::tab(&mut app_with_found_nodes(), vec2(width, 1600.0))
}

#[test]
fn p2pool_crawler_node_buttons_are_whole_in_a_window_of_the_smallest_width() {
    let screen = found_nodes(SMALLEST.x);
    assert_eq!(screen.named(&NODE_BUTTONS).len(), 5);
    assert_eq!(screen.cut_among(&NODE_BUTTONS), [] as [&str; 0]);
}

#[test]
fn p2pool_crawler_node_buttons_stand_on_one_line_in_a_window_of_the_default_width() {
    let screen = found_nodes(DEFAULT.x);
    assert_eq!(screen.lines_of(&NODE_BUTTONS), 1);
    assert_eq!(screen.cut_among(&NODE_BUTTONS), [] as [&str; 0]);
}

fn node_after_click(name: &str) -> String {
    let mut app = app_with_found_nodes();
    click(&mut app, name, draw_page);
    app.state
        .p2pool
        .selected_remote_node
        .unwrap()
        .ip
        .to_string()
}

#[test]
fn select_fastest_node_button_selects_the_first_node() {
    assert_eq!(node_after_click("Select fastest node"), "10.0.0.1");
}

#[test]
fn last_button_selects_the_node_before() {
    assert_eq!(node_after_click("⬅ Last"), "10.0.0.1");
}

#[test]
fn next_button_selects_the_node_after() {
    assert_eq!(node_after_click("Next ➡"), "10.0.0.3");
}

#[test]
fn ping_leaves_what_is_below_it_in_its_place() {
    let tops = [false, true].map(|pinging| {
        let mut app = app_with_found_nodes();
        app.ping.lock().unwrap().pinging = pinging;
        let screen = Screen::drawn(&mut app, vec2(DEFAULT.x, LARGEST.y), draw_page);
        screen.named(&["Auto-ping"])[0].2.top()
    });
    assert!((tops[0] - tops[1]).abs() < 1.0, "{tops:?}");
}

#[test]
fn local_node_option_of_the_p2pool_crawler_applies_at_once() {
    let mut app = app_on_p2pool(SubmenuP2pool::Crawler);
    let before = app.p2pool_api.lock().unwrap().prefer_local_node;
    app.state.p2pool.prefer_local_node = before;
    click(&mut app, "Auto-Switch to Local Node", draw_page);
    assert_eq!(app.state.p2pool.prefer_local_node, !before);
    assert_eq!(app.p2pool_api.lock().unwrap().prefer_local_node, !before);
}

#[test]
fn status_p2pool_long_values_stay_inside_their_column() {
    let mut app = app_on_status(SubmenuStatus::P2pool);
    // A solo block found in about a year gives one of the longest values.
    let mean = crate::utils::human::HumanTime::from_u64(37_000_000);
    let text = mean.display(false);
    app.p2pool_api.lock().unwrap().solo_block_mean = mean;
    let window = vec2(DEFAULT.x, LARGEST.y);
    let screen = Screen::tab(&mut app, window);
    let value = screen.named(&[text.as_str()])[0].2;
    assert!(value.width() < window.x / 3.0, "{value:?}");
}

// The P2Pool status of `app` in a window of the smallest width, high enough to show it all.
fn narrow_status_p2pool(mut app: App) -> Screen {
    Screen::tab(&mut app, vec2(SMALLEST.x, LARGEST.y))
}

#[test]
fn status_p2pool_with_the_longest_hashrate_fits_the_width_of_the_smallest_window() {
    let mut app = app_on_status(SubmenuStatus::P2pool);
    app.state.status.hashrate = 999.99;
    assert!(!narrow_status_p2pool(app).page_scrolls_sideways());
}

#[test]
fn status_p2pool_with_a_view_key_file_error_fits_the_width_of_the_smallest_window() {
    let app = app_on_status(SubmenuStatus::P2pool);
    app.file_window.lock().unwrap().view_key = Some(Err(LONG_MESSAGE.to_owned()));
    assert!(!narrow_status_p2pool(app).page_scrolls_sideways());
}

#[test]
fn status_p2pool_with_a_hashrate_of_three_decimals_fits_a_wide_window() {
    let mut app = app_on_status(SubmenuStatus::P2pool);
    app.state.status.manual_hash = true;
    app.state.status.hash_metric = crate::disk::status::Hash::Kilo;
    app.state.status.hashrate = 123.456;
    let screen = Screen::drawn(&mut app, vec2(1920.0, LARGEST.y), draw_page);
    assert_eq!(screen.named(&["123.456 KH/s"]).len(), 1);
    assert!(!screen.page_scrolls_sideways());
}

#[test]
fn status_p2pool_statistics_keep_their_places_with_a_manual_hashrate() {
    let mut app = app_on_status(SubmenuStatus::P2pool);
    let window = vec2(760.0, LARGEST.y);
    let lines = |app: &mut App| {
        let screen = Screen::drawn(app, window, draw_page);
        screen.lines_of(&["Monero Difficulty", "P2Pool Block Mean", "P2Pool Miners"])
    };
    let automatic = lines(&mut app);
    app.state.status.manual_hash = true;
    assert_eq!(lines(&mut app), automatic);
}

const PAYOUT_VIEWS: [&str; 4] = ["Latest", "Oldest", "Biggest", "Smallest"];

#[test]
fn payout_views_are_whole_in_the_smallest_window() {
    let screen = narrow_status_p2pool(app_on_status(SubmenuStatus::P2pool));
    assert_eq!(screen.cut_among(&PAYOUT_VIEWS), [] as [&str; 0]);
}

#[test]
fn payout_views_share_the_line_of_the_totals_in_the_default_window() {
    let line = ["Total Payouts: 0", "Latest", "Smallest"];
    assert_eq!(status_p2pool(DEFAULT).lines_of(&line), 1);
}

#[test]
fn view_key_buttons_share_the_line_of_the_key_in_the_smallest_window() {
    let screen = narrow_status_p2pool(app_on_status(SubmenuStatus::P2pool));
    assert_eq!(screen.lines_of(&["👁 Show", "🗊 Paste", "🗁 File"]), 1);
}

// A window of 1000 pixels at scale 2.
const NARROW: Vec2 = vec2(500.0, LARGEST.y);

#[test]
fn status_p2pool_fits_the_width_of_a_window_of_1000_pixels_at_scale_2() {
    let mut app = app_on_status(SubmenuStatus::P2pool);
    let screen = Screen::drawn(&mut app, NARROW, draw_page);
    assert!(!screen.page_scrolls_sideways());
}

#[test]
fn advanced_node_settings_fit_the_width_of_a_window_of_1000_pixels_at_scale_2() {
    let screen = Screen::drawn(&mut app_on_simple(Tab::Node, false), NARROW, draw_page);
    assert!(!screen.page_scrolls_sideways());
}

#[test]
fn advanced_p2pool_settings_fit_the_width_of_a_window_of_1000_pixels_at_scale_2() {
    let mut app = app_on_p2pool(SubmenuP2pool::Advanced);
    let screen = Screen::drawn(&mut app, NARROW, draw_page);
    assert!(!screen.page_scrolls_sideways());
}

#[test]
fn subtitle_of_a_tab_stands_under_its_links_in_a_window_of_1000_pixels_at_scale_2() {
    let screen = Screen::drawn(&mut app_on_simple(Tab::P2pool, true), NARROW, draw_page);
    let [link, subtitle] =
        ["P2Pool", "Decentralized pool for Monero mining"].map(|text| screen.named(&[text])[0].2);
    assert!(subtitle.top() >= link.bottom(), "{link:?} {subtitle:?}");
}

#[test]
fn advanced_xvb_settings_fit_the_width_of_a_window_of_1000_pixels_at_scale_2() {
    let screen = Screen::drawn(&mut app_on_simple(Tab::Xvb, false), NARROW, draw_page);
    assert!(!screen.page_scrolls_sideways());
}

const LONG_ADDRESS: &str = "2001:db8:1111:2222:3333:4444:5555:6666";

fn app_with_a_long_address() -> App {
    let mut app = app_on_p2pool(SubmenuP2pool::Crawler);
    app.state.p2pool.selected_remote_node = Some(RemoteNode {
        ip: LONG_ADDRESS.parse().unwrap(),
        rpc: 18081,
        zmq: 18083,
        ms: 0,
    });
    app
}

#[test]
fn node_with_a_long_address_fits_the_width_of_a_window_of_1000_pixels_at_scale_2() {
    let screen = Screen::drawn(&mut app_with_a_long_address(), NARROW, draw_page);
    assert!(!screen.page_scrolls_sideways());
}

// Opens the first drop-down list of the page of `app`. Returns the places of the open list and of
// its button.
fn open_list(mut app: App, size: Vec2) -> [Rect; 2] {
    let ctx = context();
    let mut draw = |events| draw_frame(&ctx, size, events, |ui| draw_page(&mut app, ui));
    let page = draw(vec![]);
    let mut nodes = page.nodes.iter();
    let list = nodes.find(|(_, node)| node.role() == Role::ComboBox);
    let (id, button) = list.unwrap();
    draw(vec![click_node(*id)]);
    draw(vec![]);
    draw(vec![]);
    let open = ctx.memory(|memory| {
        let mut layers = memory.areas().visible_layer_ids().into_iter();
        let popup = layers.find(|layer| layer.order == egui::Order::Foreground);
        memory.area_rect(popup.unwrap().id).unwrap()
    });
    let button = button.bounds().unwrap();
    let corner = |x: f64, y: f64| pos2(x as f32, y as f32);
    let button = Rect::from_min_max(corner(button.x0, button.y0), corner(button.x1, button.y1));
    [open, button]
}

// The first entry of the first list of the page of `app`, once the user opened it.
fn first_entry(mut app: App) -> String {
    let ctx = context();
    let window = vec2(DEFAULT.x, LARGEST.y);
    let mut draw = |events| draw_frame(&ctx, window, events, |ui| draw_page(&mut app, ui));
    let page = draw(vec![]);
    let mut nodes = page.nodes.iter();
    let list = nodes.find(|(_, node)| node.role() == Role::ComboBox);
    draw(vec![click_node(list.unwrap().0)]);
    let open = draw(vec![]);
    let mut entries = open.nodes.iter().filter_map(|(_, node)| node.label());
    entries.find(|text| text.contains('\n')).unwrap().to_owned()
}

#[test]
fn list_calls_the_port_as_the_field_below_it() {
    let pool = first_entry(app_on_simple(Tab::Xmrig, false));
    assert!(pool.contains("Port: 3333"), "{pool}");
    let node = first_entry(app_on_p2pool(SubmenuP2pool::Advanced));
    assert!(node.contains("RPC: 18081"), "{node}");
}

// The crawler with ten found nodes: their list has a scroll bar.
fn app_with_ten_long_addresses() -> App {
    let app = app_with_a_long_address();
    let node = |nr| RemoteNode {
        ip: format!("2001:db8:1111:2222:3333:4444:5555:{nr}666")
            .parse()
            .unwrap(),
        rpc: 18081,
        zmq: 18083,
        ms: 0,
    };
    app.ping.lock().unwrap().nodes.extend((0..10).map(node));
    app
}

#[test]
fn lists_of_nodes_have_the_same_height() {
    let lists = [
        app_with_found_nodes(),
        app_on_p2pool(SubmenuP2pool::Advanced),
    ];
    let heights = lists.map(|mut app| {
        let screen = Screen::drawn(&mut app, DEFAULT, draw_page);
        screen.of_role(Role::ComboBox)[0].2.height()
    });
    assert_eq!(heights[0], heights[1]);
}

#[test]
fn open_list_of_found_nodes_is_as_wide_as_its_button() {
    let lists = [NARROW, DEFAULT].map(|size| open_list(app_with_ten_long_addresses(), size));
    let sides = lists.map(|[open, button]| (open.x_range(), button.x_range()));
    assert_eq!(sides[0].0, sides[0].1);
    assert_eq!(sides[1].0, sides[1].1);
}

#[test]
fn open_list_of_saved_nodes_is_as_wide_as_its_button() {
    let app = |host: &str| {
        let mut app = app_on_p2pool(SubmenuP2pool::Advanced);
        app.node_vec[0].1 = PoolNode::Node(Node {
            ip: host.to_owned(),
            rpc: "18081".to_owned(),
            zmq: "18083".to_owned(),
        });
        app
    };
    let long = "a-long-host-name.".repeat(5);
    let lists = [open_list(app(&long), NARROW), open_list(app("a"), DEFAULT)];
    let sides = lists.map(|[open, button]| (open.x_range(), button.x_range()));
    assert_eq!(sides[0].0, sides[0].1);
    assert_eq!(sides[1].0, sides[1].1);
}

#[test]
fn uptime_of_a_process_stands_on_one_line() {
    let screen = Screen::drawn(
        &mut app_on_status(SubmenuStatus::Processes),
        LARGEST,
        draw_page,
    );
    let uptimes = screen
        .lines
        .iter()
        .filter(|line| line.starts_with("0 second"));
    assert_eq!(uptimes.count(), 5, "{:?}", screen.lines);
}

#[test]
fn process_with_a_long_address_keeps_the_width_of_its_column() {
    let mut app = app_on_status(SubmenuStatus::Processes);
    let widest = |app: &mut App| {
        let screen = Screen::drawn(app, LARGEST, draw_page);
        let widths = screen.frames.iter().map(|frame| frame.width());
        widths.fold(0.0, f32::max)
    };
    let before = widest(&mut app);
    app.p2pool.lock().unwrap().state = ProcessState::Alive;
    app.p2pool_api.lock().unwrap().current_node = Some(Node {
        ip: LONG_ADDRESS.to_owned(),
        rpc: "18081".to_owned(),
        zmq: "18083".to_owned(),
    });
    assert_eq!(widest(&mut app), before);
}

#[test]
fn advanced_settings_fit_the_width_of_a_window_of_1000_pixels_at_scale_2() {
    let mut app = app_on_settings(SubmenuGupax::Advanced);
    let screen = Screen::drawn(&mut app, NARROW, draw_page);
    assert!(!screen.page_scrolls_sideways());
}

#[test]
fn p2pool_crawler_fits_the_width_of_a_window_of_1000_pixels_at_scale_2() {
    let screen = Screen::drawn(&mut app_with_found_nodes(), NARROW, draw_page);
    assert_eq!(screen.cut(), [] as [&str; 0]);
}

#[test]
fn crawler_sliders_line_up_in_the_default_window() {
    let screen = Screen::drawn(&mut app_with_found_nodes(), DEFAULT, draw_page);
    let sliders = screen.of_role(Role::Slider).into_iter();
    let sliders: Vec<Rect> = sliders.map(|slider| slider.2).collect();
    let lefts: Vec<f32> = sliders.iter().map(|slider| slider.left()).collect();
    assert_eq!(lefts, [lefts[0]; 4]);
}

#[test]
fn hashrate_slider_takes_the_next_line_where_it_would_be_shorter_than_its_number() {
    let window = vec2(750.0, LARGEST.y);
    let mut app = app_on_status(SubmenuStatus::P2pool);
    let screen = Screen::drawn(&mut app, window, draw_page);
    let [slider, unit] = [
        screen.of_role(Role::Slider)[0].2,
        screen.named(&["Hash"])[0].2,
    ];
    assert!(slider.top() > unit.bottom(), "{slider:?} {unit:?}");
    assert!(slider.width() > 130.0, "{slider:?}");
}

#[test]
fn crawler_sliders_take_the_line_below_their_description() {
    let screen = Screen::drawn(&mut app_with_found_nodes(), NARROW, draw_page);
    let sliders = screen.of_role(Role::Slider).into_iter();
    let shortest = sliders
        .map(|slider| slider.2.width())
        .fold(f32::INFINITY, f32::min);
    // Beside the longest description, 205 points are left.
    assert!(shortest > 300.0, "{shortest}");
}

// The first title of each statistics block of the P2Pool status.
const P2POOL_STATISTICS: [&str; 3] = ["Monero Difficulty", "Your P2Pool Hashrate", "P2Pool Miners"];

fn status_p2pool(size: Vec2) -> Screen {
    let mut app = app_on_status(SubmenuStatus::P2pool);
    Screen::tab(&mut app, size)
}

#[test]
fn status_p2pool_statistics_stand_side_by_side_in_the_default_window() {
    let screen = status_p2pool(DEFAULT);
    assert_eq!(screen.lines_of(&P2POOL_STATISTICS), 1);
}

#[test]
fn status_p2pool_statistics_stand_one_below_the_other_in_the_smallest_window() {
    let screen = status_p2pool(SMALLEST);
    assert_eq!(screen.lines_of(&P2POOL_STATISTICS), 3);
}

#[test]
fn status_p2pool_statistics_stand_one_below_the_other_on_a_1366x768_screen_at_scale_2() {
    let screen = status_p2pool(MAXIMIZED_1366X768_AT_SCALE_2);
    assert_eq!(screen.lines_of(&P2POOL_STATISTICS), 3);
}

#[test]
fn status_p2pool_statistics_one_below_the_other_leave_no_empty_space() {
    let screen = status_p2pool(vec2(SMALLEST.x, LARGEST.y));
    let end_of_first = screen.named(&["P2Pool Hashrate"])[0].2.bottom();
    let start_of_second = screen.named(&["Your P2Pool Hashrate"])[0].2.top();
    assert!(start_of_second - end_of_first < 200.0);
}

const BAR_BUTTONS: [&str; 8] = [
    "▶", "⏹", "⟲", "Simple", "Advanced", "Crawler", "Save", "Reset",
];

// The bars of the tab with the most buttons, with every process shown.
fn fullest_bars(size: Vec2) -> Screen {
    Screen::bars(&mut app_on(Tab::P2pool), size)
}

#[test]
fn bottom_bar_is_reachable_in_the_smallest_window() {
    let screen = fullest_bars(SMALLEST);
    assert_eq!(screen.named(&BAR_BUTTONS).len(), 8);
    assert_eq!(screen.out_of_reach(), (0, 0));
}

#[test]
fn bottom_bar_is_reachable_on_a_1366x768_screen_at_scale_2() {
    let screen = fullest_bars(MAXIMIZED_1366X768_AT_SCALE_2);
    assert_eq!(screen.named(&BAR_BUTTONS).len(), 8);
    assert_eq!(screen.out_of_reach(), (0, 0));
}

#[test]
fn bottom_bar_scrolls_sideways_in_the_smallest_window_at_scale_2() {
    let screen = Screen::bottom_bar(&mut app_on(Tab::P2pool), SMALLEST_AT_SCALE_2);
    // One for each direction.
    assert_eq!(screen.scroll_bars(), 2);
    assert_eq!(screen.out_of_reach(), (0, 0));
}

#[test]
fn bottom_bar_scrolls_on_a_1366x768_screen_at_scale_2() {
    let screen = fullest_bars(MAXIMIZED_1366X768_AT_SCALE_2);
    assert_eq!(screen.cut_among(&["Save"]), ["Save"]);
}

#[test]
fn bottom_bar_is_whole_on_a_1366x768_screen() {
    let screen = fullest_bars(MAXIMIZED_1366X768);
    assert_eq!(screen.named(&BAR_BUTTONS).len(), 8);
    assert_eq!(screen.cut(), [] as [&str; 0]);
}

#[test]
fn bottom_bar_is_whole_in_the_default_window() {
    let screen = fullest_bars(DEFAULT);
    assert_eq!(screen.named(&BAR_BUTTONS).len(), 8);
    assert_eq!(screen.cut(), [] as [&str; 0]);
}

#[test]
fn bottom_bar_of_the_status_tab_is_reachable_in_the_smallest_window() {
    let screen = Screen::bars(&mut app_on(Tab::Status), SMALLEST);
    assert_eq!(screen.out_of_reach(), (0, 0));
}

#[test]
fn bottom_bar_with_the_default_processes_stays_on_one_line_in_the_default_window() {
    let mut app = app();
    app.tab = Tab::P2pool;
    let screen = Screen::bars(&mut app, DEFAULT);
    assert_eq!(screen.cut(), [] as [&str; 0]);
    assert_eq!(screen.lines_of(&BAR_BUTTONS), 1);
}

#[test]
fn bottom_bar_separators_stay_inside_their_group() {
    let screen = Screen::bottom_bar(&mut app_on(Tab::P2pool), DEFAULT);
    assert_ne!(screen.separators.len(), 0);
    assert_eq!(screen.separators_out_of_frames(), 0);
}

#[test]
fn stopped_process_has_no_separator_after_its_restart_button() {
    let screen = Screen::bottom_bar(&mut app_on(Tab::P2pool), DEFAULT);
    assert_eq!(screen.separators_after("⟲"), 0);
}

#[test]
fn bottom_bar_shows_the_app_info_then_the_processes_then_the_submenu_and_save() {
    let mut app = app();
    app.tab = Tab::P2pool;
    let screen = Screen::bottom_bar(&mut app, DEFAULT);
    let version = app.name_version.as_str();
    let lefts = screen.lefts(&[version, "P2pool ⏺", "▶", "⟲", "Simple", "Reset"]);
    assert!(lefts.is_sorted(), "{lefts:?}");
}

fn bar_buttons_width(window: Vec2) -> f32 {
    let mut app = app();
    app.tab = Tab::P2pool;
    let screen = Screen::bottom_bar(&mut app, window);
    let buttons = screen.named(&BAR_BUTTONS);
    buttons.iter().map(|button| button.2.width()).sum()
}

#[test]
fn bottom_bar_buttons_take_the_free_width_of_their_line() {
    let narrower = bar_buttons_width(vec2(1400.0, 960.0));
    let wider = bar_buttons_width(vec2(1720.0, 960.0)) - narrower;
    assert!((wider - 320.0).abs() < 1.0, "{wider}");
}

#[test]
fn bottom_bar_of_a_very_wide_window_has_its_buttons_on_the_right() {
    let screen = fullest_bars(LARGEST);
    let buttons = screen.named(&BAR_BUTTONS);
    let widths: Vec<f32> = buttons
        .iter()
        .map(|button| button.2.width().round())
        .collect();
    assert_eq!(widths, [170.0; 8]);
    let place = |name| screen.named(&[name])[0].2;
    // The margins of the bar and of its groups take 14 points.
    assert!(place("Reset").right() > LARGEST.x - 16.0);
    assert!(place("⟲").right() < LARGEST.x / 2.0);
}

// The bottom bar of the tab with the most buttons, too narrow for one line and tall
// enough to show all its groups.
fn stacked_bottom_bar() -> (Screen, String) {
    let mut app = app_on(Tab::P2pool);
    let screen = Screen::bottom_bar(&mut app, vec2(SMALLEST.x, DEFAULT.y));
    (screen, app.name_version)
}

#[test]
fn narrow_bottom_bar_puts_each_group_on_its_own_line() {
    let (screen, version) = stacked_bottom_bar();
    assert_eq!(screen.lines_of(&[version.as_str(), "Node ⏺", "Simple"]), 3);
    assert_eq!(screen.lines_of(&["Node ⏺", "▶"]), 1);
    assert_eq!(screen.lines_of(&["Simple", "Save"]), 1);
}

#[test]
fn stacked_bottom_bar_groups_take_the_full_width() {
    let (screen, _) = stacked_bottom_bar();
    let full = |frame: &&Rect| frame.width() > SMALLEST.x - 20.0;
    assert_eq!(screen.frames.iter().filter(full).count(), 3);
}

#[test]
fn stacked_bottom_bar_centers_the_process_status_of_a_tab_without_start_button() {
    let screen = Screen::bottom_bar(&mut app_on(Tab::Status), vec2(SMALLEST.x, DEFAULT.y));
    let left = screen.named(&["Node ⏺"])[0].2.left();
    let right = SMALLEST.x - screen.named(&["Xvb ⏺"])[0].2.right();
    assert!((left - right).abs() < 1.0, "{left} {right}");
}

#[test]
fn stacked_bottom_bar_buttons_fill_their_line() {
    let (screen, _) = stacked_bottom_bar();
    assert!(screen.named(&["⟲"])[0].2.right() > SMALLEST.x - 20.0);
    assert!(screen.named(&["Simple"])[0].2.left() < 20.0);
    assert!(screen.named(&["Reset"])[0].2.right() > SMALLEST.x - 20.0);
}

#[test]
fn save_and_reset_are_disabled_until_a_setting_changes() {
    let screen = Screen::bottom_bar(&mut app(), DEFAULT);
    assert_eq!(screen.disabled, ["Reset", "Save"]);
}

#[test]
fn save_and_reset_are_enabled_after_a_setting_changed() {
    let mut app = app();
    app.diff = true;
    let screen = Screen::bottom_bar(&mut app, DEFAULT);
    assert_eq!(screen.disabled, [] as [&str; 0]);
}

#[test]
fn bottom_bar_keeps_its_lines_when_a_key_saves_the_settings() {
    let mut app = app_with_fixed_texts(Tab::P2pool);
    app.diff = true;
    let screen = Screen::bottom_bar_on_key(&mut app, KeyPressed::S);
    assert_eq!(screen.lines_of(&BAR_BUTTONS), 2);
}

#[test]
fn bottom_bar_keeps_its_lines_when_a_key_resets_the_settings() {
    let mut app = app_with_fixed_texts(Tab::P2pool);
    app.diff = true;
    let screen = Screen::bottom_bar_on_key(&mut app, KeyPressed::R);
    assert_eq!(screen.lines_of(&BAR_BUTTONS), 2);
}

#[test]
fn reset_key_typed_in_a_text_field_keeps_the_changes() {
    let mut app = app();
    app.diff = true;
    app.state.xvb.simple = !app.state.xvb.simple;
    Screen::drawn(&mut app, DEFAULT, |app, ui| {
        let states = ProcessStatesGui::new(app);
        app.bottom_panel(ui, &KeyPressed::R, true, &states);
    });
    assert_ne!(app.state.xvb.simple, app.og.lock().unwrap().xvb.simple);
}

#[test]
fn bottom_bar_keeps_its_lines_when_a_key_stops_the_process() {
    let mut app = app_with_fixed_texts(Tab::P2pool);
    app.p2pool.lock().unwrap().state = ProcessState::Alive;
    let screen = Screen::bottom_bar_on_key(&mut app, KeyPressed::Down);
    assert_eq!(screen.lines_of(&BAR_BUTTONS), 2);
}

// An app on `tab` whose bottom bar shows the same texts on every system and in every
// version.
fn app_with_fixed_texts(tab: Tab) -> App {
    let mut app = app_on(tab);
    app.os = "System";
    app.name_version = "Gupax".to_owned();
    app
}

// The widths of the bottom bar of the P2Pool tab on one line, and of its widest group. Both include
// the margins of the bar.
const BAR_LINE: f32 = 1282.0;
const BAR_WIDEST_GROUP: f32 = 606.0;

#[test]
fn bottom_bar_whose_line_nearly_fits_stays_out_of_its_margin() {
    let mut app = app_with_fixed_texts(Tab::P2pool);
    let screen = Screen::bottom_bar(&mut app, vec2(BAR_LINE - 3.0, 300.0));
    assert_eq!(screen.frames_in_the_margin(), 0);
}

#[test]
fn widened_bottom_bar_returns_to_one_line_as_soon_as_its_line_fits() {
    // Short enough for the stacked bar to scroll.
    let [narrower, window] = [-31.0, 4.0].map(|more| vec2(BAR_LINE + more, 300.0));
    let mut app = app_with_fixed_texts(Tab::P2pool);
    let screen = Screen::bottom_bar_resized(&mut app, narrower, window);
    assert_eq!(screen.lines_of(&BAR_BUTTONS), 1);
}

#[test]
fn bottom_bar_drops_its_scroll_bars_once_the_window_fits_it() {
    // The groups take 166 of the 175 points of height. A scroll bar takes 16 points: with one in a
    // direction, the other direction needs one too.
    let [lower, window] = [300.0, 350.0].map(|height| vec2(BAR_WIDEST_GROUP + 9.0, height));
    let mut app = app_with_fixed_texts(Tab::P2pool);
    let screen = Screen::bottom_bar_resized(&mut app, lower, window);
    assert_eq!(screen.scroll_bars(), 0);
}

#[test]
fn bottom_bar_scrolls_sideways_when_its_vertical_scroll_bar_covers_a_group() {
    let mut app = app_with_fixed_texts(Tab::P2pool);
    let screen = Screen::bottom_bar(&mut app, vec2(BAR_WIDEST_GROUP + 9.0, 300.0));
    assert_eq!(screen.scroll_bars(), 2);
}

#[test]
fn bottom_bar_on_one_line_shows_no_scroll_bar() {
    // At this width, the groups are wider than the bar by a fraction of a point.
    let mut app = app_with_fixed_texts(Tab::About);
    let screen = Screen::bottom_bar(&mut app, vec2(845.0, DEFAULT.y));
    assert_eq!(screen.scroll_bars(), 0);
}

#[test]
fn stacked_bottom_bar_that_fits_its_window_shows_no_scroll_bar() {
    assert_eq!(stacked_bottom_bar().0.scroll_bars(), 0);
}

const LARGEST: Vec2 = vec2(crate::APP_MAX_WIDTH, crate::APP_MAX_HEIGHT);

fn long_lines(screen: Screen) -> Vec<String> {
    let long = |line: &String| line.chars().count() > 70;
    screen.lines.into_iter().filter(long).collect()
}

fn tab_long_lines(mut app: App) -> Vec<String> {
    long_lines(Screen::tab(&mut app, LARGEST))
}

#[test]
fn long_message_lines_hold_70_characters_at_most() {
    let text = "You are trying to downgrade Gupax. This is really dangerous as you could loose \
                the ability to upgrade it and be stuck on the old version.";
    let screen = message(text, ErrorButtons::Okay, LARGEST);
    assert_eq!(long_lines(screen), [] as [String; 0]);
}

// The lengths of the sliders of `app`. Also checks that their numbers stay in their frames.
fn slider_lengths(mut app: App) -> Vec<f32> {
    app.state.gupax.selected_width = APP_MAX_WIDTH as u16;
    app.state.gupax.selected_height = APP_MAX_HEIGHT as u16;
    app.state.gupax.selected_scale = APP_MAX_SCALE;
    let screen = Screen::drawn(&mut app, vec2(DEFAULT.x, LARGEST.y), draw_page);
    let around = |number: Rect| {
        screen
            .frames
            .iter()
            .any(|frame| frame.contains_rect(number))
    };
    let numbers = screen.of_role(Role::SpinButton).into_iter();
    assert!(numbers.map(|number| number.2).all(around));
    let sliders = screen.of_role(Role::Slider).into_iter();
    sliders.map(|slider| slider.2.width()).collect()
}

#[test]
fn group_of_the_peers_keeps_its_width_when_a_number_gets_longer() {
    let widest = [99, 100].map(|peers| {
        let mut app = app_on_simple(Tab::Node, false);
        app.state.node.out_peers = peers;
        app.state.node.in_peers = 10;
        let screen = Screen::drawn(&mut app, vec2(DEFAULT.x, LARGEST.y), draw_page);
        let slider = screen.of_role(Role::Slider)[0].2;
        let around = screen.frames.iter().filter(|f| f.contains_rect(slider));
        around.map(|f| f.right()).fold(f32::INFINITY, f32::min)
    });
    assert_eq!(widest[0], widest[1]);
}

#[test]
fn sliders_of_a_group_have_the_same_length() {
    let size = slider_lengths(app_on_settings(SubmenuGupax::Advanced));
    let node = slider_lengths(app_on_simple(Tab::Node, false));
    let p2pool = slider_lengths(app_on_p2pool(SubmenuP2pool::Advanced));
    let lengths = [size, node, p2pool];
    let first = lengths.each_ref().map(|lengths| vec![lengths[0]; 3]);
    assert_eq!(lengths, first);
}

fn hover_text_width(size: Vec2) -> f32 {
    let ctx = context();
    draw_frame(&ctx, size, vec![], |ui| draw_page(&mut app(), ui));
    ctx.global_style().spacing.tooltip_width
}

#[test]
fn hover_texts_fit_a_window_narrower_than_their_lines() {
    let width = hover_text_width(NARROW);
    assert!(width < NARROW.x && width > NARROW.x - 30.0, "{width}");
}

#[test]
fn hover_texts_hold_70_characters_a_line_in_a_wide_window() {
    let ctx = context();
    let mut line = 0.0;
    draw_frame(&ctx, LARGEST, vec![], |ui| {
        line = crate::miscs::line_width(ui)
    });
    assert_eq!(hover_text_width(LARGEST), line);
}

#[test]
fn p2pool_crawler_warning_takes_two_lines_in_a_window_of_the_smallest_width() {
    let mut app = app_on_p2pool(SubmenuP2pool::Crawler);
    let screen = Screen::tab(&mut app, vec2(SMALLEST.x, LARGEST.y));
    let warning = "WARNING: It is recommended to run/use your own Monero Node (hover for details)";
    assert_eq!(screen.lines_in(warning), 2);
}

// A message longer than a line, as the message of an error can be.
const LONG_MESSAGE: &str =
    "The message of an error that happened in the middle of a step, longer than a line.";

#[test]
fn update_progress_lines_hold_70_characters_at_most() {
    let app = app_on_settings(SubmenuGupax::Updates);
    app.update.lock().unwrap().msg = LONG_MESSAGE.to_owned();
    assert_eq!(tab_long_lines(app), [] as [String; 0]);
}

#[test]
fn crawl_and_ping_progress_lines_hold_70_characters_at_most() {
    let mut app = app_on_p2pool(SubmenuP2pool::Crawler);
    app.crawler.lock().unwrap().msg = LONG_MESSAGE.to_owned();
    app.ping.lock().unwrap().msg = LONG_MESSAGE.to_owned();
    // In a larger window, the frame of the crawl has room for 70 characters only.
    let screen = Screen::tab(&mut app, vec2(1900.0, LARGEST.y));
    assert_eq!(long_lines(screen), [] as [String; 0]);
}

#[test]
fn hashrate_against_the_benchmarks_holds_70_characters_a_line() {
    // Under the highest benchmark, then over it.
    let long = [1_000.0, 1_000_000.0].map(|hashrate| {
        let app = app_on_benchmarks();
        app.xmrig.lock().unwrap().state = crate::helper::ProcessState::Alive;
        app.xmrig_api.lock().unwrap().hashrate_raw = hashrate;
        app.xmrig_api.lock().unwrap().hashrate = "[12.345 KH/s]".to_owned();
        tab_long_lines(app)
    });
    assert_eq!(long, [[], []] as [[String; 0]; 2]);
}

#[test]
fn payout_sync_progress_holds_70_characters_a_line() {
    let app = app_on_status(SubmenuStatus::P2pool);
    app.gupax_p2pool_api.lock().unwrap().sync = LONG_MESSAGE.to_owned();
    assert_eq!(tab_long_lines(app), [] as [String; 0]);
}

#[test]
fn reset_question_lines_hold_70_characters_at_most() {
    let screen = message(LONG_MESSAGE, ErrorButtons::ResetState, LARGEST);
    assert_eq!(long_lines(screen), [] as [String; 0]);
}

#[test]
fn console_lines_keep_their_length() {
    let mut app = app_on(Tab::Xmrig);
    let line =
        "[2026-12-20 10:00:00.000]  net  use pool 127.0.0.1:3333 with a line of console output";
    app.xmrig_api.lock().unwrap().output = line.to_owned();
    let screen = Screen::tab(&mut app, LARGEST);
    assert!(screen.lines.contains(&line.to_owned()));
}

fn click_bar_button(app: &mut App, name: &str) {
    click(app, name, draw_bottom_bar);
}

// Clicks `name` in the bottom bar of the Node, XMRig, XMRig-Proxy and XvB tabs, one at a time.
// Returns after each click whether each of these tabs shows its simple settings.
fn simple_after_click(simple: bool, name: &str) -> [[bool; 4]; 4] {
    [Tab::Node, Tab::Xmrig, Tab::XmrigProxy, Tab::Xvb].map(|tab| {
        let mut app = app_on_simple(tab, simple);
        click_bar_button(&mut app, name);
        let state = &app.state;
        let (node, xmrig) = (state.node.simple, state.xmrig.simple);
        [node, xmrig, state.xmrig_proxy.simple, state.xvb.simple]
    })
}

#[test]
fn advanced_button_opens_the_advanced_settings_of_its_tab() {
    let expected = [
        [false, true, true, true],
        [true, false, true, true],
        [true, true, false, true],
        [true, true, true, false],
    ];
    assert_eq!(simple_after_click(true, "Advanced"), expected);
}

#[test]
fn simple_button_opens_the_simple_settings_of_its_tab() {
    let expected = [
        [true, false, false, false],
        [false, true, false, false],
        [false, false, true, false],
        [false, false, false, true],
    ];
    assert_eq!(simple_after_click(false, "Simple"), expected);
}

#[test]
fn submenu_button_opens_its_submenu() {
    let status = app_on_status(SubmenuStatus::Processes);
    let changed = settings_changed_in(draw_bottom_bar, status, "Benchmarks");
    assert_eq!(changed, ["submenu = \"Benchmarks\""]);
    let settings = app_on_settings(SubmenuGupax::Simple);
    let changed = settings_changed_in(draw_bottom_bar, settings, "Advanced");
    assert_eq!(changed, ["submenu = \"Advanced\""]);
    let p2pool = app_on_p2pool(SubmenuP2pool::Simple);
    let changed = settings_changed_in(draw_bottom_bar, p2pool, "Crawler");
    assert_eq!(changed, ["submenu = \"Crawler\""]);
}

#[test]
fn advanced_button_of_the_xvb_tab_gives_the_advanced_mode_to_xvb() {
    let mut app = app_on(Tab::Xvb);
    app.state.xvb.mode = XvbModeChoice::Hero;
    click_bar_button(&mut app, "Advanced");
    assert_eq!(app.xvb_api.lock().unwrap().runtime_mode, XvbMode::Hero);
}

#[test]
fn simple_button_of_the_xvb_tab_gives_the_simple_mode_to_xvb() {
    let mut app = app_on(Tab::Xvb);
    app.state.xvb.simple = false;
    app.xvb_api.lock().unwrap().runtime_mode = XvbMode::Hero;
    click_bar_button(&mut app, "Simple");
    assert_eq!(app.xvb_api.lock().unwrap().runtime_mode, XvbMode::Auto);
}

// An app with an unsaved change: the XvB tab was switched to Advanced. It saves to `dir`.
fn app_with_a_change(dir: &std::path::Path) -> App {
    let mut app = app();
    app.state_path = dir.join("state.toml");
    app.node_path = dir.join("node.toml");
    app.pool_path = dir.join("pool.toml");
    app.state.xvb.simple = false;
    app.diff = true;
    app
}

#[test]
fn reset_key_brings_the_saved_settings_back() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app_with_a_change(dir.path());
    Screen::bottom_bar_on_key(&mut app, KeyPressed::R);
    assert!(app.state.xvb.simple);
}

#[test]
fn reset_button_brings_the_saved_settings_back() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app_with_a_change(dir.path());
    click_bar_button(&mut app, "Reset");
    assert!(app.state.xvb.simple);
}

#[test]
fn save_key_saves_the_changed_settings() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app_with_a_change(dir.path());
    Screen::bottom_bar_on_key(&mut app, KeyPressed::S);
    assert!(!app.og.lock().unwrap().xvb.simple);
}

#[test]
fn save_button_saves_the_changed_settings() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app_with_a_change(dir.path());
    click_bar_button(&mut app, "Save");
    assert!(!app.og.lock().unwrap().xvb.simple);
}

fn app_with_p2pool_alive() -> App {
    let app = app_on(Tab::P2pool);
    app.p2pool.lock().unwrap().state = ProcessState::Alive;
    app
}

// P2Pool ready to start with a local node that is stopped. Its start ends with a message about
// that node, or about a P2Pool that runs on this machine.
fn app_with_p2pool_ready(dir: &std::path::Path) -> App {
    crate::helper::keep_no_process_file_open();
    let mut app = app_on(Tab::P2pool);
    let path = dir.join(ProcessName::P2pool.binary_name());
    std::fs::write(&path, "").unwrap();
    #[cfg(unix)]
    crate::disk::set_unix_750_perms(&path).unwrap();
    app.state.gupax.p2pool_path = path.to_str().unwrap().to_owned();
    app.state.p2pool.local_node = true;
    app.state.p2pool.address = "44hintoFpuo3ugKfcqJvh5BmrsTRpnTasJmetKC4VXCt6QDtbHVuixdTtsm6Ptp7Y8haXnJ6j8Gj2dra8CKy5ewz7Vi9CYW".to_owned();
    app
}

#[test]
fn stop_button_stops_the_process() {
    let mut app = app_with_p2pool_alive();
    click_bar_button(&mut app, "⏹");
    assert_eq!(app.p2pool.lock().unwrap().signal, ProcessSignal::Stop);
}

#[test]
fn stop_key_stops_the_process() {
    let mut app = app_with_p2pool_alive();
    Screen::bottom_bar_on_key(&mut app, KeyPressed::Down);
    assert_eq!(app.p2pool.lock().unwrap().signal, ProcessSignal::Stop);
}

#[test]
fn restart_button_restarts_the_process() {
    let mut app = app_with_p2pool_alive();
    click_bar_button(&mut app, "⟲");
    assert_eq!(app.p2pool.lock().unwrap().signal, ProcessSignal::Restart);
}

#[test]
fn restart_key_restarts_the_process() {
    let mut app = app_with_p2pool_alive();
    Screen::bottom_bar_on_key(&mut app, KeyPressed::Up);
    assert_eq!(app.p2pool.lock().unwrap().signal, ProcessSignal::Restart);
}

#[test]
fn start_button_tries_to_start_the_process() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app_with_p2pool_ready(dir.path());
    click_bar_button(&mut app, "▶");
    assert!(app.error_state.error);
}

#[test]
fn start_key_tries_to_start_the_process() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app_with_p2pool_ready(dir.path());
    Screen::bottom_bar_on_key(&mut app, KeyPressed::Up);
    assert!(app.error_state.error);
}

#[test]
fn bottom_bar_that_stacks_for_another_tab_shows_its_buttons_at_once() {
    // The bar of the About tab fits one line of this window, the bar of the P2Pool tab
    // takes three.
    let screen = Screen::tab_switched(Tab::About, Tab::P2pool, 1, vec2(1250.0, 960.0));
    assert_eq!(screen.lines_of(&BAR_BUTTONS), 2);
    assert_eq!(screen.cut_among(&BAR_BUTTONS), [] as [&str; 0]);
}

// Checks that the button `name` is at its final place from the first frame of the tab `to`.
#[track_caller]
fn assert_in_place_at_once(name: &str, from: Tab, to: Tab, size: Vec2) {
    let button = |frames| Screen::tab_switched(from, to, frames, size).named(&[name])[0].2;
    assert_eq!(button(1), button(5));
}

#[test]
fn bottom_bar_higher_than_the_one_of_the_last_tab_is_in_place_at_once() {
    let window = vec2(485.0, 960.0);
    assert_in_place_at_once("Benchmarks", Tab::About, Tab::Status, window);
}

#[test]
fn bottom_bar_shows_no_needless_scroll_bar_for_another_tab_at_once() {
    let bars = |frames| {
        let window = vec2(555.0, 480.0);
        Screen::tab_switched(Tab::P2pool, Tab::Status, frames, window).scroll_bars()
    };
    assert_eq!(bars(1), bars(5));
}

#[test]
fn bottom_bar_that_scrolls_for_another_tab_is_in_place_at_once() {
    let window = vec2(568.0, 480.0);
    assert_in_place_at_once("Save", Tab::About, Tab::P2pool, window);
}

#[test]
fn page_scrolled_to_its_end_stays_there_after_a_visit_to_a_tab_with_a_lower_bottom_bar() {
    let mut app = app_with_fixed_texts(Tab::P2pool);
    app.state.p2pool.submenu = SubmenuP2pool::Advanced;
    let ctx = context();
    // Shows `tab` for a second. Returns the end of the page.
    let mut show = |tab, events| {
        app.tab = tab;
        draw_frame(&ctx, DEFAULT, events, |ui| draw_tab(&mut app, ui));
        let tree = draw_later(&ctx, DEFAULT, |ui| draw_tab(&mut app, ui));
        let sliders = tree.nodes.iter().filter(|(_, n)| n.role() == Role::Slider);
        let ends = sliders.map(|(_, slider)| slider.bounds().unwrap().y1);
        ends.fold(0.0, f64::max)
    };
    let top = show(Tab::P2pool, vec![]);
    let end = show(Tab::P2pool, wheel_at(pos2(20.0, 120.0), -5000.0));
    assert!(end < top);
    show(Tab::About, vec![]);
    assert_eq!(show(Tab::P2pool, vec![]), end);
}

#[test]
fn frames_of_the_xvb_statistics_have_the_same_space_on_every_side() {
    let window = vec2(SMALLEST.x, LARGEST.y);
    let screen = Screen::drawn(&mut app_on_simple(Tab::Xvb, true), window, draw_page);
    let around = |field| {
        let field = screen.named(&[field])[0].2;
        let frames = screen.frames.iter().filter(|f| f.contains_rect(field));
        *frames.min_by(|a, b| a.area().total_cmp(&b.area())).unwrap()
    };
    let first = around(crate::XVB_FAILURE_FIELD);
    let beside = around(crate::XVB_DONATED_1H_FIELD);
    let below = around(crate::XVB_ROUND_TYPE_FIELD);
    assert_eq!(first.top(), beside.top());
    assert_eq!(below.top() - first.bottom(), beside.left() - first.right());
}
