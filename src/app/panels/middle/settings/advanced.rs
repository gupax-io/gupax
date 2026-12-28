use egui::{Slider, Ui};
use log::debug;
use strum::IntoEnumIterator;

use crate::{
    app::panels::lines::{choice_lines, value_lines},
    app::panels::sections::{Columns, Section, row, slider_row},
    app::{
        App, Tab,
        panels::middle::{common::toggle::toggle_ui_compact, settings::path_binary},
    },
    components::gupax::Ratio,
    disk::state::BundledProcess,
    utils::constants::{
        APP_MAX_HEIGHT, APP_MAX_SCALE, APP_MAX_WIDTH, APP_MIN_HEIGHT, APP_MIN_SCALE, APP_MIN_WIDTH,
        GUPAX_ADJUST, GUPAX_HEIGHT, GUPAX_LOCK_HEIGHT, GUPAX_LOCK_WIDTH, GUPAX_NO_LOCK,
        GUPAX_RENDERER, GUPAX_SCALE, GUPAX_SET, GUPAX_TAB, GUPAX_WIDTH,
    },
};

// What a button beside the sliders of the window size does.
enum SizeAction {
    Lock(Ratio),
    Set,
}

impl App {
    pub fn show_settings_advanced(&mut self, ui: &mut Ui) {
        ui.vertical(|ui| {
            self.show_settings_simple(ui);
            // Saved [Tab]
            debug!("Gupax Tab | Rendering [Tab] selector");
            let default_tab = Section::new("Default Tab").help(GUPAX_TAB);
            default_tab.show(ui, |ui| {
                let tabs: Vec<Tab> = Tab::iter().collect();
                let default = &mut self.state.gupax.tab;
                value_lines(ui, default, &tabs, Tab::msg_default_tab, 0.0);
            });
            let mut columns = Columns::new(ui);
            debug!("Gupax Tab | Rendering Node/P2Pool/XMRig/XMRig-Proxy path selection");
            let paths = Section::new("Node/P2Pool/XMRig/XMRig-Proxy PATHs");
            let paths = paths.help("Gupax is online");
            columns.section(0, paths, |ui| self.binary_paths(ui));
            debug!("Gupax Tab | Rendering resolution sliders");
            let size = Section::new("Width/Height/Scaling Adjustment").help(GUPAX_ADJUST);
            columns.section(1, size, |ui| self.window_size(ui));
            columns.next_row();
            debug!("Gupax Tab | Rendering Notification checkbox");
            let notifications = Section::new("Notifications").help(GUPAX_ADJUST);
            columns.section(0, notifications, |ui| self.notification_options(ui));
            debug!("Gupax Tab | Rendering Renderer chooser");
            let renderer = Section::new("[WGPU]/[GLOW] Renderer").help(GUPAX_RENDERER);
            columns.section(1, renderer, |ui| self.renderer(ui));
            columns.end(ui);
        });
    }

    fn binary_paths(&mut self, ui: &mut Ui) {
        BundledProcess::iter().for_each(|name| {
            path_binary(
                self.state.gupax.path_binary(&name),
                name.process_name(),
                ui,
                &self.file_window,
            )
        });
        let mut guard = self.file_window.lock().unwrap();
        if guard.picked_p2pool {
            self.state.gupax.p2pool_path.clone_from(&guard.p2pool_path);
            guard.picked_p2pool = false;
        }
        if guard.picked_xmrig {
            self.state.gupax.xmrig_path.clone_from(&guard.xmrig_path);
            guard.picked_xmrig = false;
        }
        if guard.picked_xp {
            self.state
                .gupax
                .xmrig_proxy_path
                .clone_from(&guard.xmrig_proxy_path);
            guard.picked_xp = false;
        }
        if guard.picked_node {
            self.state.gupax.node_path.clone_from(&guard.node_path);
            guard.picked_node = false;
        }
    }

    fn window_size(&mut self, ui: &mut Ui) {
        let gupax = &mut self.state.gupax;
        match gupax.ratio {
            Ratio::None => (),
            Ratio::Width => {
                let height = (gupax.selected_width as f64 / 1.333).round();
                gupax.selected_height = height as u16;
            }
            Ratio::Height => {
                let width = (gupax.selected_height as f64 * 1.333).round();
                gupax.selected_width = width as u16;
            }
        }
        ui.add_enabled_ui(gupax.ratio != Ratio::Height, |ui| {
            let (least, most) = (APP_MIN_WIDTH as u16, APP_MAX_WIDTH as u16);
            let slider = Slider::new(&mut gupax.selected_width, least..=most);
            let label = format!("Width [{least}-{most}]");
            slider_row(ui, &label, GUPAX_WIDTH, slider);
        });
        ui.add_enabled_ui(gupax.ratio != Ratio::Width, |ui| {
            let (least, most) = (APP_MIN_HEIGHT as u16, APP_MAX_HEIGHT as u16);
            let slider = Slider::new(&mut gupax.selected_height, least..=most);
            let label = format!("Height [{least}-{most}]");
            slider_row(ui, &label, GUPAX_HEIGHT, slider);
        });
        let scales = APP_MIN_SCALE..=APP_MAX_SCALE;
        let slider = Slider::new(&mut gupax.selected_scale, scales).step_by(0.1);
        let label = format!("Scaling [{APP_MIN_SCALE}..{APP_MAX_SCALE}]");
        slider_row(ui, &label, GUPAX_SCALE, slider);

        ui.style_mut().override_text_style = Some(egui::TextStyle::Button);
        // Width/Height locks
        let actions = [
            (
                "Lock to width",
                GUPAX_LOCK_WIDTH,
                SizeAction::Lock(Ratio::Width),
            ),
            (
                "Lock to height",
                GUPAX_LOCK_HEIGHT,
                SizeAction::Lock(Ratio::Height),
            ),
            ("No lock", GUPAX_NO_LOCK, SizeAction::Lock(Ratio::None)),
            ("Set", GUPAX_SET, SizeAction::Set),
        ];
        let choices = actions.iter().map(|(text, help, action)| {
            let selected = match action {
                SizeAction::Lock(lock) => Some(gupax.ratio == *lock),
                SizeAction::Set => None,
            };
            (selected, (*text).into(), *help)
        });
        let choices = choices.collect();
        if let Some(nr) = choice_lines(ui, choices, 0.0) {
            match actions[nr].2 {
                SizeAction::Lock(lock) => gupax.ratio = lock,
                SizeAction::Set => self.apply_window_size(ui.ctx()),
            }
        }
    }

    fn renderer(&mut self, ui: &mut Ui) {
        row(ui, "Renderer", |ui| {
            ui.label("WGPU");
            let toggle = toggle_ui_compact(&mut self.state.gupax.renderer_use_glow, ui);
            let glow = ui.label("GLOW");
            let toggle = toggle.labelled_by(glow.id);
            if toggle
                .on_hover_text("Disabled: WGPU\nEnabled: GLOW")
                .clicked()
            {
                *self.restart.lock().unwrap() = true
            }
        });
    }
}
