use egui::{Button, Label, RichText, ScrollArea, Slider, TextStyle, Vec2};
use log::debug;
use strum::IntoEnumIterator;

use crate::{
    app::panels::lines::{choice_lines, next_separated_block, value_lines, width_button},
    app::{
        App, Tab,
        panels::middle::{
            common::{state_edit_field::slider_field, toggle::toggle_ui_compact},
            settings::path_binary,
        },
    },
    components::gupax::Ratio,
    disk::state::BundledProcess,
    utils::constants::{
        APP_MAX_HEIGHT, APP_MAX_SCALE, APP_MAX_WIDTH, APP_MIN_HEIGHT, APP_MIN_SCALE, APP_MIN_WIDTH,
        GUPAX_ADJUST, GUPAX_HEIGHT, GUPAX_LOCK_HEIGHT, GUPAX_LOCK_WIDTH, GUPAX_NO_LOCK,
        GUPAX_RENDERER, GUPAX_SCALE, GUPAX_SET, GUPAX_TAB, GUPAX_WIDTH, LIGHT_GRAY,
    },
};

// What a button beside the sliders of the window size does.
enum SizeAction {
    Lock(Ratio),
    Set,
}

impl App {
    pub fn show_settings_advanced(&mut self, ui: &mut egui::Ui) {
        ui.vertical(|ui| {
            self.show_settings_simple(ui);
            debug!("Gupax Tab | Rendering Node/P2Pool/XMRig/XMRig-Proxy path selection");
            // need to clone bool so file_window is not locked across a thread
            let window_busy = self.file_window.lock().unwrap().thread.to_owned();
            ui.group(|ui| {
                ui.push_id(2, |ui| {
                    ui.vertical_centered(|ui| {
                        ui.add(Label::new(
                            RichText::new("Node/P2Pool/XMRig/XMRig-Proxy PATHs")
                                .underline()
                                .color(LIGHT_GRAY),
                        ))
                        .on_hover_text("Gupax is online");
                    });
                    ui.separator();
                    BundledProcess::iter().for_each(|name| {
                        path_binary(
                            self.state.gupax.path_binary(&name),
                            name.process_name(),
                            ui,
                            window_busy,
                            &self.file_window,
                        )
                    });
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
                drop(guard);
            });
            // Saved [Tab]
            debug!("Gupax Tab | Rendering [Tab] selector");
            ui.group(|ui| {
                ui.vertical_centered(|ui| {
                    ui.add(Label::new(
                        RichText::new("Default Tab").underline().color(LIGHT_GRAY),
                    ))
                    .on_hover_text(GUPAX_TAB);
                });
                ui.separator();
                let tabs: Vec<Tab> = Tab::iter().collect();
                let default = &mut self.state.gupax.tab;
                value_lines(ui, default, &tabs, Tab::msg_default_tab, 0.0);
            });

            // Gupax App resolution sliders
            debug!("Gupax Tab | Rendering resolution sliders");
            ui.group(|ui| {
                ui.vertical_centered(|ui| {
                    ui.add(Label::new(
                        RichText::new("Width/Height/Scaling Adjustment")
                            .underline()
                            .color(LIGHT_GRAY),
                    ))
                    .on_hover_text(GUPAX_ADJUST);
                    ui.separator();
                });
                ui.horizontal_wrapped(|ui| {
                    ui.vertical(|ui| {
                        ui.set_max_width(ui.available_width() / 2.0);
                        match self.state.gupax.ratio {
                            Ratio::None => (),
                            Ratio::Width => {
                                let width = self.state.gupax.selected_width as f64;
                                let height = (width / 1.333).round();
                                self.state.gupax.selected_height = height as u16;
                            }
                            Ratio::Height => {
                                let height = self.state.gupax.selected_height as f64;
                                let width = (height * 1.333).round();
                                self.state.gupax.selected_width = width as u16;
                            }
                        }
                        // let height = height / 3.5;
                        // let size = vec2(width, height);
                        let longest = format!("{APP_MAX_SCALE:.3}");
                        ui.add_enabled_ui(self.state.gupax.ratio != Ratio::Height, |ui| {
                            let description = format!(
                                " Width   [{}-{}]:",
                                APP_MIN_WIDTH as u16, APP_MAX_WIDTH as u16
                            );
                            let range = APP_MIN_WIDTH as u16..=APP_MAX_WIDTH as u16;
                            let slider = Slider::new(&mut self.state.gupax.selected_width, range);
                            slider_field(ui, &description, GUPAX_WIDTH, &longest, slider);
                        });
                        ui.add_enabled_ui(self.state.gupax.ratio != Ratio::Width, |ui| {
                            let description = format!(
                                " Height  [{}-{}]:",
                                APP_MIN_HEIGHT as u16, APP_MAX_HEIGHT as u16
                            );
                            let range = APP_MIN_HEIGHT as u16..=APP_MAX_HEIGHT as u16;
                            let slider = Slider::new(&mut self.state.gupax.selected_height, range);
                            slider_field(ui, &description, GUPAX_HEIGHT, &longest, slider);
                        });
                        let description = format!(" Scaling   [{APP_MIN_SCALE}..{APP_MAX_SCALE}]:");
                        let scale = &mut self.state.gupax.selected_scale;
                        let slider = Slider::new(scale, APP_MIN_SCALE..=APP_MAX_SCALE).step_by(0.1);
                        slider_field(ui, &description, GUPAX_SCALE, &longest, slider);
                    });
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
                    let width = |text| width_button(ui, text, &TextStyle::Button);
                    let widest = actions.iter().map(|a| width(a.0)).fold(0.0, f32::max);
                    next_separated_block(ui, widest);
                    let ratio = &mut self.state.gupax.ratio;
                    let choices = actions.iter().map(|(text, help, action)| {
                        let selected = match action {
                            SizeAction::Lock(lock) => Some(ratio == lock),
                            SizeAction::Set => None,
                        };
                        (selected, (*text).into(), *help)
                    });
                    let choices = choices.collect();
                    if let Some(nr) = choice_lines(ui, choices, 0.0) {
                        match actions[nr].2 {
                            SizeAction::Lock(lock) => *ratio = lock,
                            SizeAction::Set => {
                                let size = Vec2::new(
                                    self.state.gupax.selected_width as f32,
                                    self.state.gupax.selected_height as f32,
                                );
                                ui.ctx().send_viewport_cmd(
                                    egui::viewport::ViewportCommand::InnerSize(size),
                                );
                                self.must_resize = true;
                            }
                        }
                    }
                });
            });
            debug!("Gupax Tab | Rendering Renderer chooser");
            ui.group(|ui| {
                ui.vertical_centered(|ui| {
                    let label = ui
                        .add(Label::new(
                            RichText::new("[WGPU]/[GLOW] Renderer")
                                .underline()
                                .color(LIGHT_GRAY),
                        ))
                        .on_hover_text(GUPAX_RENDERER);
                    ui.separator();
                    if toggle_ui_compact(&mut self.state.gupax.renderer_use_glow, ui)
                        .labelled_by(label.id)
                        .on_hover_text("Disabled: WGPU\nEnabled: GLOW")
                        .clicked()
                    {
                        *self.restart.lock().unwrap() = true
                    }
                });
            });
            debug!("Gupax Tab | Rendering Notification checkbox");
            ui.group(|ui| {
                ui.vertical_centered(|ui| {
                    ui.add(Label::new(
                        RichText::new("Notifications").underline().color(LIGHT_GRAY),
                    ))
                    .on_hover_text(GUPAX_ADJUST);
                    ui.separator();
                    self.notification_options(ui);
                });
            });
        });
    }
}
