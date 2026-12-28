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

use egui::{Context, Vec2, ViewportBuilder, ViewportCommand, vec2};
use winit::dpi::PhysicalPosition;
use winit::monitor::MonitorHandle;
use winit::window::Window;

use super::{App, WindowState};
use crate::{APP_MIN_HEIGHT, APP_MIN_WIDTH};
use crate::{APP_SCREEN_RESERVE_BELOW, APP_SCREEN_RESERVE_HEIGHT, APP_SCREEN_RESERVE_WIDTH};

/// The stages of the first window, until its size is checked. A window created again from the tray
/// keeps its size, and stays at the last stage.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum FirstWindow {
    /// Placed by the desktop.
    #[default]
    New,
    /// Off-screen, see [`crate::tray::start_as_background_app`].
    Parked,
    /// Brought back from off-screen.
    Unparked,
    /// Checked against the room its screen leaves.
    Fitted,
}

impl FirstWindow {
    /// The stage of a window about to be created. `last` is the stage of the previous window. A
    /// window started in the tray is hidden until the user shows it.
    pub fn of_creation(last: Self, state: WindowState) -> Self {
        match (last, state) {
            (Self::Fitted, WindowState::Visible) => Self::Fitted,
            (_, WindowState::Visible) => Self::New,
            _ => Self::Parked,
        }
    }
}

impl App {
    /// Where to move the window started in the tray when it is first shown. It was off-screen.
    pub fn unpark_window(&mut self, place: Option<Place>) -> Option<Vec2> {
        if self.first_window != FirstWindow::Parked {
            return None;
        }
        self.first_window = FirstWindow::Unparked;
        // `fit_window` centers the window again once it is on its screen.
        Some(place.map_or(Vec2::splat(64.0), Place::centered))
    }

    /// Resize the window to the size of the settings, or to the room its screen leaves.
    pub fn apply_window_size(&mut self, ctx: &Context) {
        let gupax = &self.state.gupax;
        let mut size = vec2(gupax.selected_width.into(), gupax.selected_height.into());
        if let Some(monitor) = monitor(ctx) {
            size = fit_screen(size, monitor);
        }
        self.resize_window(ctx, size);
        self.must_resize = true;
    }

    /// Resize the window to `size`, in logical pixels.
    fn resize_window(&mut self, ctx: &Context, size: Vec2) {
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(size / ctx.zoom_factor()));
        self.size_set = Some((size, ctx.cumulative_frame_nr()));
    }

    /// Where to move the window in this frame. The first window is reduced to the room its screen
    /// leaves.
    pub fn new_corner(&mut self, ctx: &Context, place: impl Fn() -> Option<Place>) -> Option<Vec2> {
        let corner = self.corner_after_resize(ctx, &place);
        self.fit_window(ctx, place).or(corner)
    }

    // New corner of the window after its size changed, if it goes past the edge of its screen. egui
    // changes the size at the end of a frame. macOS then keeps the lower edge of the window in place.
    fn corner_after_resize(
        &mut self,
        ctx: &Context,
        place: impl Fn() -> Option<Place>,
    ) -> Option<Vec2> {
        let resized = |set: &mut (Vec2, u64)| set.1 < ctx.cumulative_frame_nr();
        let (size, _) = self.size_set.take_if(resized)?;
        let place = place()?;
        let corner = place.kept(size);
        (corner != place.corner).then_some(corner)
    }

    // Reduce the first window to the room its screen leaves. Returns the corner that centers a
    // window started in the tray.
    fn fit_window(&mut self, ctx: &Context, place: impl Fn() -> Option<Place>) -> Option<Vec2> {
        if matches!(self.first_window, FirstWindow::Parked | FirstWindow::Fitted) {
            return None;
        }
        // In a frame that changes the scale, such as the first one, the size of the monitor
        // is still measured with the previous scale.
        let scale = (ctx.zoom_factor(), ctx.cumulative_frame_nr());
        if self.scale_set.0 != scale.0 {
            self.scale_set = scale;
        }
        let (ready, maximized) = ctx.input(|i| {
            let viewport = i.viewport();
            // egui uses a default size until the window has one.
            let sized = i.raw.screen_rect.is_some();
            // On X11, winit gives the first monitor of the server until the window is placed. The
            // window gets the focus after that.
            let focused = viewport.focused == Some(true);
            let known = viewport.monitor_size.is_some();
            let maximized = viewport.maximized == Some(true) || viewport.fullscreen == Some(true);
            (sized && focused && known, maximized)
        });
        if self.scale_set.1 == scale.1 || !ready {
            return None;
        }
        let stage = std::mem::replace(&mut self.first_window, FirstWindow::Fitted);
        let monitor = monitor(ctx).filter(|_| !maximized)?;
        let window = ctx.viewport_rect().size() * ctx.zoom_factor();
        let fitting = fit_screen(window, monitor);
        if fitting != window {
            self.resize_window(ctx, fitting);
        }
        let unparked = stage == FirstWindow::Unparked;
        unparked.then(place).flatten().map(Place::centered)
    }
}

/// The monitor of the window, in logical pixels: the unit of the size settings, of the title bar
/// and of the desktop panels.
fn monitor(ctx: &Context) -> Option<Vec2> {
    let monitor = ctx.input(|i| i.viewport().monitor_size)? * ctx.zoom_factor();
    listed(monitor).then_some(monitor)
}

// winit gives a monitor of one pixel when the X server lists none.
fn listed(monitor: Vec2) -> bool {
    monitor.min_elem() > 10.0
}

/// Reduces the size `window` to the room left on a screen of size `monitor`, in logical pixels.
fn fit_screen(window: Vec2, monitor: Vec2) -> Vec2 {
    let reserve = vec2(APP_SCREEN_RESERVE_WIDTH, APP_SCREEN_RESERVE_HEIGHT);
    let smallest = vec2(APP_MIN_WIDTH, APP_MIN_HEIGHT);
    window.min((monitor - reserve).max(smallest))
}

/// Moves `corner` so that a window of size `window` stays on a screen of size `monitor`, above the
/// panels at its bottom. In logical pixels.
fn corner_in_room(corner: Vec2, window: Vec2, monitor: Vec2) -> Vec2 {
    let free = monitor - window;
    let end = vec2(free.x, free.y - APP_SCREEN_RESERVE_BELOW);
    // On Windows, a window at the edge of the screen has its invisible border past that edge.
    corner.min(end).max(corner.min(Vec2::ZERO))
}

fn centered_corner(window: Vec2, monitor: Vec2) -> Vec2 {
    let corner = (monitor - window) / 2.0;
    corner_in_room(corner.max(Vec2::ZERO), window, monitor)
}

/// Move `window` to `corner` of the desktop, in physical pixels.
pub fn move_window(window: &Window, corner: Vec2) {
    window.set_outer_position(PhysicalPosition::new(corner.x, corner.y));
}

/// The size of a new window. `size` is the `requested` one, limited by eframe to the largest
/// monitor.
fn fit_capped(size: Vec2, requested: Vec2) -> Vec2 {
    let capped = |size: f32, requested: f32| {
        if size < requested {
            size
        } else {
            f32::INFINITY
        }
    };
    let monitor = vec2(capped(size.x, requested.x), capped(size.y, requested.y));
    fit_screen(size, monitor)
}

pub fn fit_new_window(builder: ViewportBuilder, requested: Vec2) -> ViewportBuilder {
    let size = builder.inner_size.unwrap_or(requested);
    builder.with_inner_size(fit_capped(size, requested))
}

/// A window and its screen on the desktop, in physical pixels.
#[derive(Clone, Copy)]
pub struct Place {
    corner: Vec2,
    window: Vec2,
    /// Corner of the screen.
    origin: Vec2,
    screen: Vec2,
    scale: f32,
}

impl Place {
    /// `None` on Wayland, for a window off the screens on macOS, and for a maximized window: it is
    /// no longer maximized once it is moved.
    pub fn of(window: &Window) -> Option<Self> {
        let maximized = window.is_maximized() || window.fullscreen().is_some();
        let monitor = window.current_monitor().filter(|_| !maximized)?;
        Self::on(window, monitor)
    }

    /// The place of an off-screen window, on the primary screen.
    pub fn on_primary(window: &Window) -> Option<Self> {
        Self::on(window, window.primary_monitor()?)
    }

    fn on(window: &Window, monitor: MonitorHandle) -> Option<Self> {
        let corner = window.outer_position().ok()?;
        let (size, origin, screen) = (window.inner_size(), monitor.position(), monitor.size());
        let screen = vec2(screen.width as f32, screen.height as f32);
        let place = Self {
            corner: vec2(corner.x as f32, corner.y as f32),
            window: vec2(size.width as f32, size.height as f32),
            origin: vec2(origin.x as f32, origin.y as f32),
            screen,
            scale: monitor.scale_factor() as f32,
        };
        listed(screen).then_some(place)
    }

    /// Its corner with the new `size`, in logical pixels, moved when needed to stay on the screen.
    fn kept(self, size: Vec2) -> Vec2 {
        let screen = self.screen / self.scale;
        let corner = (self.corner - self.origin) / self.scale;
        self.on_desktop(corner_in_room(corner, fit_screen(size, screen), screen))
    }

    /// Its corner once centered on its screen.
    fn centered(self) -> Vec2 {
        let screen = self.screen / self.scale;
        let window = fit_screen(self.window / self.scale, screen);
        self.on_desktop(centered_corner(window, screen))
    }

    fn on_desktop(self, corner: Vec2) -> Vec2 {
        (self.origin + corner * self.scale).round()
    }
}

/// Move a new window before it shows: Windows can place a large one past the edge of its screen.
pub fn place_new_window(window: &Window) {
    let Some(place) = Place::of(window) else {
        return;
    };
    let corner = place.kept(place.window / place.scale);
    if corner != place.corner {
        move_window(window, corner);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::panels::tests::{DEFAULT, SMALLEST, app};
    use egui::{RawInput, Rect, ViewportId, ViewportInfo, pos2};

    const ROOM_OF_768: f32 = 768.0 - APP_SCREEN_RESERVE_HEIGHT;

    // The size of the window in a frame, if it has one yet, and the state of its viewport.
    type Frame = (Option<Vec2>, ViewportInfo);

    // Three frames of a window `size`, enough for a new window to settle.
    fn three_frames(size: Vec2, viewport: ViewportInfo) -> [Frame; 3] {
        std::array::from_fn(|_| (Some(size), viewport.clone()))
    }

    fn inner_size(command: &ViewportCommand) -> Option<Vec2> {
        match command {
            ViewportCommand::InnerSize(size) => Some(*size),
            _ => None,
        }
    }

    fn sizes_asked_by(app: &mut App, zoom: f32, frames: &[Frame]) -> Vec<Vec2> {
        sizes_asked_in(&Context::default(), app, zoom, frames)
    }

    // `ctx` can have drawn frames at another scale.
    fn sizes_asked_in(ctx: &Context, app: &mut App, zoom: f32, frames: &[Frame]) -> Vec<Vec2> {
        ctx.set_zoom_factor(zoom);
        let mut asked = vec![];
        for (window, viewport) in frames {
            let input = RawInput {
                screen_rect: window.map(|window| Rect::from_min_size(pos2(0.0, 0.0), window)),
                viewports: [(ViewportId::ROOT, viewport.clone())].into_iter().collect(),
                ..Default::default()
            };
            let output = ctx.run_ui(input, |ui| {
                app.fit_window(ui.ctx(), || None);
            });
            let commands = &output.viewport_output[&ViewportId::ROOT].commands;
            asked.extend(commands.iter().filter_map(inner_size));
            output.drop_without_applying_deltas();
        }
        asked
    }

    fn sizes_asked_over(zoom: f32, frames: &[Frame]) -> Vec<Vec2> {
        let mut app = app();
        sizes_asked_by(&mut app, zoom, frames)
    }

    fn sizes_asked(window: Vec2, viewport: ViewportInfo) -> Vec<Vec2> {
        sizes_asked_over(1.0, &three_frames(window, viewport))
    }

    fn monitor(size: Vec2) -> ViewportInfo {
        ViewportInfo {
            monitor_size: Some(size),
            focused: Some(true),
            ..Default::default()
        }
    }

    #[test]
    fn new_window_taller_than_the_room_of_its_screen_is_reduced_once() {
        let asked = sizes_asked(vec2(1280.0, 768.0), monitor(vec2(1366.0, 768.0)));
        assert_eq!(asked, [vec2(1280.0, ROOM_OF_768)]);
    }

    #[test]
    fn new_window_wider_than_the_room_of_its_screen_is_reduced_once() {
        let asked = sizes_asked(vec2(1024.0, 600.0), monitor(vec2(1024.0, 768.0)));
        assert_eq!(asked, [vec2(944.0, 600.0)]);
    }

    // A new window of the default size, which eframe limited to `size`.
    fn fitted(size: Vec2) -> ViewportBuilder {
        let capped = ViewportBuilder::default().with_inner_size(size);
        fit_new_window(capped, DEFAULT)
    }

    #[test]
    fn new_window_eframe_capped_to_its_screen_leaves_the_room_of_that_screen() {
        let window = fitted(vec2(1280.0, 768.0));
        assert_eq!(window.inner_size, Some(vec2(1280.0, ROOM_OF_768)));
    }

    #[test]
    fn new_window_eframe_did_not_cap_keeps_its_size() {
        assert_eq!(fitted(DEFAULT).inner_size, Some(DEFAULT));
    }

    #[test]
    fn new_window_on_windows_is_raised_above_the_taskbar() {
        let (window, monitor) = (vec2(1280.0, ROOM_OF_768), vec2(1366.0, 768.0));
        let corner = corner_in_room(vec2(52.0, 52.0), window, monitor);
        assert_eq!(corner.x, 52.0);
        assert!(corner.y + window.y + TITLE_BAR_AND_TASKBAR <= monitor.y);
    }

    #[test]
    fn new_window_on_windows_keeps_its_place_on_a_large_screen() {
        let corner = vec2(208.0, 208.0);
        let moved = corner_in_room(corner, DEFAULT, vec2(2560.0, 1440.0));
        assert_eq!(moved, corner);
    }

    // A second screen of 1920x1080 pixels, right of the first one and lower, at 125%.
    const ORIGIN: Vec2 = vec2(2560.0, 200.0);
    const SCREEN: Vec2 = vec2(1920.0, 1080.0);

    fn place_on_the_second_screen(corner: Vec2, window: Vec2) -> Place {
        Place {
            corner: ORIGIN + corner,
            window,
            origin: ORIGIN,
            screen: SCREEN,
            scale: 1.25,
        }
    }

    #[test]
    fn new_window_on_windows_is_raised_on_its_own_screen() {
        let place = place_on_the_second_screen(vec2(65.0, 400.0), vec2(1600.0, 800.0));
        let room = APP_SCREEN_RESERVE_BELOW * 1.25;
        let raised = ORIGIN + vec2(65.0, 1080.0 - 800.0 - room);
        assert_eq!(place.kept(place.window / 1.25), raised);
    }

    #[test]
    fn new_window_on_windows_with_the_room_below_it_stays_on_its_own_screen() {
        let place = place_on_the_second_screen(vec2(33.0, 33.0), vec2(1000.0, 800.0));
        assert_eq!(place.kept(place.window / 1.25), place.corner);
    }

    #[test]
    fn window_shown_from_the_tray_is_centered_on_its_own_screen() {
        let place = place_on_the_second_screen(vec2(0.0, 0.0), vec2(1000.0, 500.0));
        assert_eq!(place.centered(), ORIGIN + vec2(460.0, 290.0));
    }

    // New corner of a window at `corner` of a 1366x768 screen, after the Set button gave it the
    // default size.
    fn corner_after_set(corner: Vec2) -> Option<Vec2> {
        let mut app = app();
        let ctx = Context::default();
        let set = |ui: &mut egui::Ui| app.apply_window_size(ui.ctx());
        ctx.run_ui(RawInput::default(), set)
            .drop_without_applying_deltas();
        let place = Place {
            corner,
            window: SMALLEST,
            origin: Vec2::ZERO,
            screen: vec2(1366.0, 768.0),
            scale: 1.0,
        };
        app.corner_after_resize(&ctx, || Some(place))
    }

    #[test]
    fn set_button_keeps_the_end_of_the_window_on_the_screen() {
        let end = vec2(86.0, APP_SCREEN_RESERVE_HEIGHT - APP_SCREEN_RESERVE_BELOW);
        assert_eq!(corner_after_set(vec2(600.0, 250.0)), Some(end));
    }

    #[test]
    fn set_button_leaves_a_window_with_the_room_for_its_size_in_its_place() {
        assert_eq!(corner_after_set(vec2(10.0, 10.0)), None);
        // The invisible border of a window at the left edge.
        assert_eq!(corner_after_set(vec2(-8.0, 0.0)), None);
    }

    #[test]
    fn new_window_that_fits_its_screen_keeps_its_size() {
        let asked = sizes_asked(DEFAULT, monitor(vec2(2560.0, 1440.0)));
        assert_eq!(asked, []);
    }

    // Size the Set button gives a window at `zoom`, on a screen of `screen` logical pixels.
    fn size_set(zoom: f32, screen: Vec2) -> Vec2 {
        let ctx = Context::default();
        ctx.set_zoom_factor(zoom);
        let mut app = app();
        let input = || RawInput {
            viewports: [(ViewportId::ROOT, monitor(screen / zoom))]
                .into_iter()
                .collect(),
            ..Default::default()
        };
        ctx.run_ui(input(), |_| {}).drop_without_applying_deltas();
        let output = ctx.run_ui(input(), |ui| app.apply_window_size(ui.ctx()));
        let commands = &output.viewport_output[&ViewportId::ROOT].commands;
        let size = commands.iter().find_map(inner_size).unwrap();
        output.drop_without_applying_deltas();
        size
    }

    #[test]
    fn set_button_gives_the_window_the_size_of_the_settings() {
        assert_eq!(size_set(1.0, vec2(2560.0, 1440.0)), DEFAULT);
    }

    #[test]
    fn set_button_counts_the_size_in_the_points_of_the_scale() {
        assert_eq!(size_set(2.0, vec2(2560.0, 1440.0)), DEFAULT / 2.0);
    }

    #[test]
    fn set_button_leaves_the_room_of_the_screen() {
        let size = size_set(1.0, vec2(1366.0, 768.0));
        assert_eq!(size, vec2(1280.0, ROOM_OF_768));
    }

    #[test]
    fn set_button_leaves_the_room_of_a_screen_under_the_smallest_size() {
        // A screen of 1920x1080 at 250%.
        let size = size_set(1.0, vec2(768.0, 432.0));
        assert_eq!(size, vec2(688.0, SMALLEST.y));
    }

    #[test]
    fn new_maximized_window_keeps_its_size() {
        let maximized = ViewportInfo {
            maximized: Some(true),
            ..monitor(vec2(1366.0, 768.0))
        };
        assert_eq!(sizes_asked(vec2(1366.0, 698.0), maximized), []);
    }

    #[test]
    fn new_fullscreen_window_keeps_its_size() {
        let fullscreen = ViewportInfo {
            fullscreen: Some(true),
            ..monitor(vec2(1366.0, 768.0))
        };
        assert_eq!(sizes_asked(vec2(1366.0, 768.0), fullscreen), []);
    }

    #[test]
    fn new_window_on_a_screen_of_the_smallest_size_keeps_that_size() {
        assert_eq!(sizes_asked(SMALLEST, monitor(SMALLEST)), []);
    }

    #[test]
    fn new_window_waits_for_a_frame_that_gives_its_size() {
        let monitor = monitor(vec2(1366.0, 768.0));
        let window = Some(vec2(1280.0, 768.0));
        let frames = [
            (None, monitor.clone()),
            (None, monitor.clone()),
            (window, monitor),
        ];
        assert_eq!(sizes_asked_over(1.0, &frames), [vec2(1280.0, ROOM_OF_768)]);
    }

    #[test]
    fn new_window_is_fitted_to_the_monitor_known_once_it_has_the_focus() {
        let window = Some(vec2(1280.0, 768.0));
        let unfocused = ViewportInfo {
            focused: Some(false),
            ..monitor(vec2(2560.0, 1440.0))
        };
        let frames = [
            (window, unfocused.clone()),
            (window, unfocused),
            (window, monitor(vec2(1366.0, 768.0))),
        ];
        assert_eq!(sizes_asked_over(1.0, &frames), [vec2(1280.0, ROOM_OF_768)]);
    }

    #[test]
    fn new_window_at_scale_2_is_reduced_in_the_points_of_that_scale() {
        let first = (Some(vec2(1340.0, 740.0)), monitor(vec2(1366.0, 768.0)));
        let next = (Some(vec2(670.0, 370.0)), monitor(vec2(683.0, 384.0)));
        let asked = sizes_asked_over(2.0, &[first, next.clone(), next]);
        assert_eq!(asked, [vec2(643.0, ROOM_OF_768 / 2.0)]);
    }

    const STATES: [WindowState; 3] = [
        WindowState::Visible,
        WindowState::StartingInTray,
        WindowState::HiddenToTray,
    ];

    #[test]
    fn window_created_again_stays_fitted() {
        let stage = FirstWindow::of_creation(FirstWindow::Fitted, WindowState::Visible);
        assert_eq!(stage, FirstWindow::Fitted);
    }

    #[test]
    fn window_is_off_screen_while_gupax_is_in_the_tray() {
        let parked = FirstWindow::Parked;
        let stages = [FirstWindow::New, FirstWindow::Fitted]
            .map(|last| STATES.map(|state| FirstWindow::of_creation(last, state)));
        assert_eq!(stages[0], [FirstWindow::New, parked, parked]);
        assert_eq!(stages[1], [FirstWindow::Fitted, parked, parked]);
    }

    #[test]
    fn window_started_in_the_tray_is_fitted_once_it_is_shown() {
        let mut app = app();
        app.first_window = FirstWindow::Parked;
        let frames = three_frames(vec2(1280.0, 768.0), monitor(vec2(1366.0, 768.0)));
        let parked = sizes_asked_by(&mut app, 1.0, &frames);
        app.first_window = FirstWindow::Unparked;
        let shown = sizes_asked_by(&mut app, 1.0, &frames);
        assert_eq!((parked, shown), (vec![], vec![vec2(1280.0, ROOM_OF_768)]));
    }

    // Corners given to a window of `size` started in the tray. The first one is for its first show,
    // on the `primary` screen if it is known. The second one is for the screen where it is `shown`.
    fn corners_of_a_window_shown(size: Vec2, primary: Option<Vec2>, shown: Vec2) -> [Vec2; 2] {
        let ctx = Context::default();
        let mut app = app();
        app.first_window = FirstWindow::Parked;
        let place = |screen| Place {
            corner: Vec2::ZERO,
            window: size,
            origin: Vec2::ZERO,
            screen,
            scale: 1.0,
        };
        let mut corner = None;
        let mut fit = |app: &mut App| {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
                viewports: [(ViewportId::ROOT, monitor(shown))].into_iter().collect(),
                ..Default::default()
            };
            let output = ctx.run_ui(input, |ui| {
                corner = app.fit_window(ui.ctx(), || Some(place(shown)));
            });
            output.drop_without_applying_deltas();
            corner
        };
        assert_eq!(fit(&mut app), None);
        let first = app.unpark_window(primary.map(place));
        // The first frame sets the scale. The next one measures the screen with it.
        assert_eq!(fit(&mut app), None);
        [first, fit(&mut app)].map(Option::unwrap)
    }

    // The title bar and the taskbar of Windows 11.
    const TITLE_BAR_AND_TASKBAR: f32 = 31.0 + 48.0;

    #[test]
    fn window_shown_from_the_tray_stays_above_the_taskbar() {
        let screen = vec2(1920.0, 1080.0);
        let window = vec2(1280.0, screen.y - APP_SCREEN_RESERVE_HEIGHT);
        let corners = corners_of_a_window_shown(window, Some(screen), screen);
        assert_eq!(corners.map(|corner| corner.x), [320.0; 2]);
        let ends = corners.map(|corner| corner.y + window.y + TITLE_BAR_AND_TASKBAR);
        assert!(ends[0] <= screen.y && ends[1] <= screen.y, "{ends:?}");
    }

    #[test]
    fn new_window_reduced_from_its_top_is_raised_above_the_dock() {
        let (screen, high) = (vec2(1366.0, 768.0), vec2(1280.0, 768.0));
        let mut app = app();
        let ctx = Context::default();
        let mut corner = |window: Vec2| {
            let place = Place {
                corner: vec2(0.0, screen.y - window.y),
                window,
                origin: Vec2::ZERO,
                screen,
                scale: 1.0,
            };
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), window)),
                viewports: [(ViewportId::ROOT, monitor(screen))].into_iter().collect(),
                ..Default::default()
            };
            let mut corner = [None; 2];
            let output = ctx.run_ui(input, |ui| {
                // egui can lay out a frame twice.
                corner = [0; 2].map(|_| app.new_corner(ui.ctx(), || Some(place)));
            });
            output.drop_without_applying_deltas();
            corner[0].or(corner[1])
        };
        // The first frame sets the scale. The second one reduces the window.
        assert_eq!([corner(high), corner(high)], [None; 2]);
        let raised = APP_SCREEN_RESERVE_HEIGHT - APP_SCREEN_RESERVE_BELOW;
        let reduced = vec2(high.x, ROOM_OF_768);
        assert_eq!(corner(reduced), Some(vec2(0.0, raised)));
        assert_eq!(corner(reduced), None);
    }

    #[test]
    fn window_shown_from_the_tray_is_centered_on_a_large_screen() {
        let screen = vec2(2560.0, 1440.0);
        let corners = corners_of_a_window_shown(DEFAULT, Some(screen), screen);
        assert_eq!(corners, [vec2(640.0, 240.0); 2]);
    }

    #[test]
    fn window_shown_from_the_tray_is_centered_at_the_size_its_screen_leaves() {
        // The window is reduced to 944 points.
        let screen = vec2(1024.0, 768.0);
        let corners = corners_of_a_window_shown(vec2(1024.0, 600.0), Some(screen), screen);
        assert_eq!(corners.map(|corner| corner.x), [40.0; 2]);
    }

    #[test]
    fn window_shown_from_the_tray_is_centered_on_the_screen_it_comes_to() {
        // The desktop can put it on another screen than the primary one.
        let window = vec2(1280.0, 600.0);
        let primary = Some(vec2(1920.0, 1080.0));
        let corners = corners_of_a_window_shown(window, primary, vec2(1366.0, 768.0));
        assert_eq!(corners.map(|corner| corner.x), [320.0, 43.0]);
    }

    #[test]
    fn window_shown_from_the_tray_is_centered_on_a_screen_unknown_before() {
        let window = vec2(1280.0, 600.0);
        let corners = corners_of_a_window_shown(window, None, vec2(1920.0, 1080.0));
        assert_eq!(corners.map(|corner| corner.x), [64.0, 320.0]);
    }

    // A window as high as a 1920x1080 monitor at 125% allows. A point is `pixels` pixels.
    fn hidpi_frame(pixels: f32) -> Frame {
        let room = 1080.0 - APP_SCREEN_RESERVE_HEIGHT * 1.25;
        let window = vec2(1600.0, room) / pixels;
        (Some(window), monitor(vec2(1920.0, 1080.0) / pixels))
    }

    // The scale changes after the first frame: a point goes from 1.25 pixel to one pixel.
    fn frames_of_a_new_scale() -> [Frame; 3] {
        [hidpi_frame(1.25), hidpi_frame(1.0), hidpi_frame(1.0)]
    }

    #[test]
    fn window_shown_in_the_frame_that_sets_its_scale_is_fitted_by_the_next_frame() {
        let ctx = Context::default();
        let mut app = app();
        app.first_window = FirstWindow::Parked;
        sizes_asked_in(&ctx, &mut app, 1.0, &[hidpi_frame(1.25), hidpi_frame(1.25)]);
        app.first_window = FirstWindow::Unparked;
        let asked = sizes_asked_in(&ctx, &mut app, 0.8, &frames_of_a_new_scale());
        assert_eq!(asked, []);
    }

    #[test]
    fn new_window_whose_scale_is_set_on_its_second_frame_is_fitted_by_the_frame_after() {
        let ctx = Context::default();
        let mut app = app();
        sizes_asked_in(&ctx, &mut app, 1.0, &[hidpi_frame(1.25)]);
        let asked = sizes_asked_in(&ctx, &mut app, 0.8, &frames_of_a_new_scale());
        assert_eq!(asked, []);
    }

    #[test]
    fn new_window_on_an_x_server_listing_no_monitor_keeps_its_size() {
        let window = Some(vec2(1280.0, 768.0));
        let none = (window, monitor(vec2(1.0, 1.0)));
        let listed_later = (window, monitor(vec2(1366.0, 768.0)));
        let frames = [none.clone(), none, listed_later];
        assert_eq!(sizes_asked_over(1.0, &frames), []);
    }

    #[test]
    fn new_window_at_scale_0_5_on_an_x_server_listing_no_monitor_keeps_its_size() {
        // One pixel is two points at this scale.
        let frames = three_frames(vec2(2560.0, 1536.0), monitor(vec2(2.0, 2.0)));
        assert_eq!(sizes_asked_over(0.5, &frames), []);
    }

    #[test]
    fn window_created_again_from_the_tray_keeps_its_size() {
        let mut app = app();
        let frames = three_frames(vec2(1280.0, 768.0), monitor(vec2(1366.0, 768.0)));
        sizes_asked_by(&mut app, 1.0, &frames);
        let frames = three_frames(vec2(1300.0, 700.0), monitor(vec2(1366.0, 768.0)));
        assert_eq!(sizes_asked_by(&mut app, 1.0, &frames), []);
    }

    #[test]
    fn window_options_reduce_a_new_window_eframe_capped_to_its_screen() {
        let options = crate::inits::init_options(Some(DEFAULT), FirstWindow::New);
        let capped = ViewportBuilder::default().with_inner_size(vec2(1280.0, 768.0));
        let builder = options.window_builder.unwrap()(capped);
        assert_eq!(builder.inner_size, Some(vec2(1280.0, ROOM_OF_768)));
    }

    #[test]
    fn window_options_keep_the_size_of_a_window_created_again() {
        let options = crate::inits::init_options(Some(DEFAULT), FirstWindow::Fitted);
        assert!(options.window_builder.is_none());
    }
}
