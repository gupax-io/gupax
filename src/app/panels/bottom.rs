use std::sync::{Arc, OnceLock};

use crate::app::eframe_impl::{ProcessStateGui, ProcessStatesGui};
use crate::app::keys::KeyPressed;
use crate::app::panels::lines::group_margin;
use crate::app::submenu_enum::Submenu;
use crate::disk::node::Node;
use crate::disk::pool::Pool;
use crate::disk::state::{Gupax, GupaxTheme, State};
use crate::helper::node::{CheckLocalOutsideNode, spawn_local_outside_checker};
use crate::helper::xvb::algorithm::XvbMode;
use crate::helper::{Helper, ProcessName, ProcessState};
use crate::miscs::DisabledHover;
use crate::miscs::height_txt_before_button;
use crate::utils::constants::*;
use crate::utils::errors::{ErrorButtons, ErrorFerris, NodeLaunch};
use crate::utils::macros::sleep;
use crate::utils::regex::Regexes;
use egui::*;
use egui_flex::{Flex, FlexInstance, FlexItem};
use log::{debug, error, warn};

use crate::app::Tab;
use crate::helper::ProcessState::*;
impl crate::app::App {
    #[allow(clippy::too_many_arguments)]
    pub fn bottom_panel(
        &mut self,
        ui: &mut egui::Ui,
        key: &KeyPressed,
        wants_input: bool,
        states: &ProcessStatesGui,
    ) {
        // Bottom: app info + state/process buttons
        debug!("App | Rendering BOTTOM bar");
        // Height left under the top bar.
        let room = ui.available_height();
        super::bottom_panel(ui, Self::bottom_bar_id(self.tab), true, |ui| {
            // The width of the bar when it shows no scroll bar.
            let available = ui.available_width();
            // Whether a group was wider than the bar on the previous pass.
            let sideways_id = ui.id().with("sideways");
            let sideways = ui.data(|d| d.get_temp(sideways_id)).unwrap_or_default();
            // A horizontal scroll bar takes this from the height, a vertical one from the width.
            let bar = ui.spacing().scroll.allocated_width();
            let under = if sideways { bar } else { 0.0 };
            let area = ScrollArea::vertical().hscroll(sideways);
            let area = area.max_height(room / 2.0);
            let area = area.min_scrolled_height(room / 2.0 - under);
            let groups = area.show(ui, |ui| {
                self.bar_groups(ui, available, key, wants_input, states)
            });
            let higher = groups.content_size.y > room / 2.0;
            let beside = if higher { bar } else { 0.0 };
            let wider = groups.inner > available - beside;
            ui.data_mut(|d| d.insert_temp(sideways_id, wider));
            if wider != sideways {
                ui.ctx().request_discard("sideways scroll bar");
            }
        });
    }

    // egui remembers the height of the bar of each tab. A page keeps its scroll position when the
    // user comes back from a tab with a lower bar.
    pub(super) fn bottom_bar_id(tab: Tab) -> Id {
        Id::new(("bottom", tab as u8))
    }

    // Returns the width of the widest group.
    fn bar_groups(
        &mut self,
        ui: &mut Ui,
        available: f32,
        key: &KeyPressed,
        wants_input: bool,
        states: &ProcessStatesGui,
    ) -> f32 {
        ui.style_mut().override_text_style = Some(TextStyle::Button);
        // A small space between the widgets lets the bar keep one line in a narrow window.
        ui.spacing_mut().item_spacing.x = 3.0;
        let height = height_txt_before_button(ui, &TextStyle::Button);
        // A text field takes the keys typed in it.
        let key = if wants_input { &KeyPressed::None } else { key };
        // Widths of the groups on one line, measured on the previous pass. egui_flex asks for
        // another pass when a width changes.
        let widths_id = ui.id().with("one_line_widths");
        let last: Option<Widths> = ui.data(|d| d.get_temp(widths_id));
        let last = last.unwrap_or(Widths {
            least: 0.0,
            most: f32::INFINITY,
        });
        let line = match available {
            available if available >= last.most => BarLine::Wide,
            available if available >= last.least => BarLine::Full,
            _ => BarLine::Stacked,
        };
        let flex = match line {
            BarLine::Stacked => Flex::vertical(),
            BarLine::Full | BarLine::Wide => Flex::horizontal(),
        };
        let flex = flex.w_full();
        let shown = &self.state.gupax.show_processes;
        let shown: Vec<_> = states.iter().filter(|s| shown.contains(&s.name)).collect();
        let widths = flex.show(ui, |flex| {
            let mut widths = vec![bar_group(flex, |ui| self.app_info(ui, height))];
            if let Some(name) = self.tab.linked_process() {
                let process = states.find(name);
                widths.push(self.run_actions(flex, &shown, process, key, height, line));
            } else if !shown.is_empty() {
                widths.push(bar_group(flex, |ui| Self::statuses(ui, &shown, height)));
            }
            if line == BarLine::Wide {
                flex.grow();
            }
            widths.push(self.submenu_save_reset(flex, key, height, line));
            widths
        });
        let widths = widths.inner;
        // A wide line has a gap more, before the groups on the right.
        let gaps = widths.len() as f32 * ui.spacing().item_spacing.x;
        let least = widths.iter().map(|group| group.least);
        let most = widths.iter().map(|group| group.most);
        let line = Widths {
            least: least.clone().sum::<f32>() + gaps - ui.spacing().item_spacing.x,
            most: most.sum::<f32>() + gaps,
        };
        ui.data_mut(|d| d.insert_temp(widths_id, line));
        least.fold(0.0, f32::max)
    }

    fn app_info(&mut self, ui: &mut Ui, height: f32) {
        self.version(ui, height);
        ui.add(Separator::default());
        ui.add_sized([0.0, height], Label::new(self.os));
        ui.add(Separator::default());
        self.theme_show(ui);
    }

    fn statuses(ui: &mut Ui, shown: &[&ProcessStateGui], height: f32) {
        for (count, process) in shown.iter().enumerate() {
            if count > 0 {
                ui.add(Separator::default());
            }
            Self::status_process(process, ui, height);
        }
    }

    fn version(&self, ui: &mut Ui, height: f32) {
        // ui.add_space(space);
        if *self.restart.lock().unwrap() {
            ui.add_sized(
                [0.0, height],
                Label::new(RichText::new(&self.name_version).color(YELLOW)),
            )
            .on_hover_text(GUPAX_SHOULD_RESTART);
        } else {
            ui.add_sized([0.0, height], Label::new(&self.name_version));
        }
    }
    fn theme_show(&mut self, ui: &mut Ui) {
        let icon = match self.state.gupax.theme {
            GupaxTheme::Dark => "🌙",
            GupaxTheme::Light => "🌞",
            GupaxTheme::System => "🔳",
        };
        if ui
            .add(Button::new(icon))
            .on_hover_text_at_pointer(self.state.gupax.theme.helper())
            .clicked()
        {
            self.toggle_theme(ui.ctx());
        }
    }
    fn toggle_theme(&mut self, ctx: &egui::Context) {
        self.state.gupax.theme = match self.state.gupax.theme {
            GupaxTheme::Dark => GupaxTheme::Light,
            GupaxTheme::Light => GupaxTheme::System,
            GupaxTheme::System => GupaxTheme::Dark,
        };

        self.set_theme(ctx);
    }
    fn status_look(process: &ProcessStateGui) -> (Color32, &'static str) {
        let color;
        let hover_text = match process.state {
            Alive => {
                color = GREEN;
                match process.name {
                    ProcessName::Node => NODE_ALIVE,
                    ProcessName::P2pool => P2POOL_ALIVE,
                    ProcessName::Xmrig => XMRIG_ALIVE,
                    ProcessName::XmrigProxy => XMRIG_PROXY_ALIVE,
                    ProcessName::Xvb => XVB_ALIVE,
                }
            }
            Dead => {
                color = GRAY;
                match process.name {
                    ProcessName::Node => NODE_DEAD,
                    ProcessName::P2pool => P2POOL_DEAD,
                    ProcessName::Xmrig => XMRIG_DEAD,
                    ProcessName::XmrigProxy => XMRIG_PROXY_DEAD,
                    ProcessName::Xvb => XVB_DEAD,
                }
            }
            Failed => {
                color = RED;
                match process.name {
                    ProcessName::Node => NODE_FAILED,
                    ProcessName::P2pool => P2POOL_FAILED,
                    ProcessName::Xmrig => XMRIG_FAILED,
                    ProcessName::XmrigProxy => XMRIG_PROXY_FAILED,
                    ProcessName::Xvb => XVB_FAILED,
                }
            }
            Unresponsive if process.name == ProcessName::Node => {
                color = RED;
                NODE_UNRESPONSIVE
            }
            Syncing | NotMining | Unresponsive => {
                color = ORANGE;
                match process.name {
                    ProcessName::Node => NODE_SYNCING,
                    ProcessName::P2pool => P2POOL_SYNCING,
                    ProcessName::Xmrig => XMRIG_NOT_MINING,
                    ProcessName::XmrigProxy => XMRIG_PROXY_NOT_MINING,
                    ProcessName::Xvb => XVB_PUBLIC_ONLY,
                }
            }
            Middle | Waiting => {
                color = YELLOW;
                match process.name {
                    ProcessName::Node => NODE_MIDDLE,
                    ProcessName::P2pool => P2POOL_MIDDLE,
                    ProcessName::Xmrig => XMRIG_MIDDLE,
                    ProcessName::XmrigProxy => XMRIG_PROXY_MIDDLE,
                    ProcessName::Xvb => XVB_MIDDLE,
                }
            }
        };
        (color, hover_text)
    }
    fn status_process(process: &ProcessStateGui, ui: &mut Ui, height: f32) {
        let (color, hover_text) = Self::status_look(process);
        let text = format!("{} ⏺", process.name);
        ui.add_sized([0.0, height], Label::new(RichText::new(text).color(color)))
            .on_hover_text(hover_text);
    }
    fn run_actions(
        &mut self,
        flex: &mut FlexInstance,
        shown: &[&ProcessStateGui],
        process: &ProcessStateGui,
        key: &KeyPressed,
        height: f32,
        line: BarLine,
    ) -> Widths {
        let size = [height * 1.2, height];
        let (group, margin) = group_frame(flex, line == BarLine::Full);
        let row = flex.add_flex(group, Flex::horizontal().w_full(), |flex| {
            let mut actions = BarButtons::new(flex, size, line);
            if !shown.is_empty() {
                actions.fixed(|ui| Self::statuses(ui, shown, height));
                actions.separator();
            }
            let name = process.name;
            let stop_msg = format!("Stop {name}");
            let start_msg = format!("Start {name}");
            let restart_msg = format!("Restart {name}");
            if process.waiting {
                waiting_actions(&mut actions, process, key.is_down(), || {
                    process.stop(&self.helper)
                });
            } else if process.alive {
                actions.button(false, Button::new("▶")).on_disabled_hover_text_in_view(start_msg);
                actions.separator();
                // The button is drawn even when its key is pressed: the bar needs its width.
                let stop = actions.button(true, Button::new("⏹")).on_hover_text(stop_msg);
                if stop.clicked() || key.is_down() {
                    process.stop(&self.helper);
                }
                actions.separator();
                let restartable = !process.external;
                let restart = actions
                    .button(restartable, Button::new("⟲"))
                    .on_hover_text(restart_msg)
                    .on_disabled_hover_text_in_view(NODE_RESTART_DETECTED);
                if restart.clicked() || restartable && key.is_up() {
                    let _ = self.og.lock().unwrap().update_absolute_path();
                    let _ = self.state.update_absolute_path();
                    // could improve this code with helper
                    match process.name {
                        ProcessName::Node => {
                            self.launch_node(NodeLaunch::Restart);
                        }
                        ProcessName::P2pool => {
                            Helper::restart_p2pool(
                                &self.helper,
                                &self.state.p2pool,
                                &self.state.node,
                                &self.state.gupax.absolute_p2pool_path,
                                self.backup_hosts.clone(),
                                false,
                                &self.crawler
                            );
                        }
                        ProcessName::Xmrig => {
                                Helper::restart_xmrig(
                                    &self.helper,
                                    &self.state.xmrig,
                                    &self.state.p2pool,
                                    &self.state.gupax.absolute_p2pool_path,
                                    &self.state.xmrig_proxy,
                                    &self.state.gupax.absolute_xmrig_path,
                                );
                        }
                        ProcessName::XmrigProxy => {
                            Helper::restart_xp(
                                &self.helper,
                                &self.state.xmrig_proxy,
                                &self.state.p2pool,
                                &self.state.gupax.absolute_p2pool_path,
                                &self.state.gupax.absolute_xp_path,
                            );
                        }
                        ProcessName::Xvb => {
                            Helper::restart_xvb(
                                &self.helper,
                                &self.state.xvb,
                                &self.state.p2pool,
                                &self.state.gupax.absolute_p2pool_path,
                                &self.state.xmrig,
                                &self.state.xmrig_proxy,
                            );
                        }
                    }
                }
            } else {
                let text_err = self.start_ready(process).err().unwrap_or_default();
                let ui_enabled = text_err.is_empty();
                'start: {
                    let color = if ui_enabled { GREEN } else { RED };
                    let start = Button::new(RichText::new("▶").color(color));
                    let start = actions
                        .button(ui_enabled, start)
                        .on_hover_text(start_msg)
                        .on_disabled_hover_text_in_view(text_err);
                    if start.clicked() || (ui_enabled && key.is_up()) {
                        // check if process is running outside of Gupax, warn about it and do not start it.
                        // Except for Node which will be treated differently.
                        if name != ProcessName::Node && name.is_process_running(&mut self.helper.lock().unwrap().sys_info.lock().unwrap())   {
                            error!("Process already running outside: {}", name.log_name());
                            self.error_state.set(
                                PROCESS_OUTSIDE,
                                ErrorFerris::Error,
                                ErrorButtons::Okay,
                            );
                            break 'start;
                        }
                        let _ = self.og.lock().unwrap().update_absolute_path();
                        let _ = self.state.update_absolute_path();
                        // start process
                        match process.name {
                            ProcessName::Node => {
                            // check if a local node is running outside of gupax. If that's the case, check if it's compatible with p2pool. If that's the case, offer the choice to the user to use it.
                            // The scanning of nodes should take less than 100ms since it's local
                            // the checking can take a bit of time, specially if a node is running with opened ports but not responding as expected.
                            // The check needs to run in another thread.
                            let check_local_outside = Arc::new(OnceLock::new());

                            spawn_local_outside_checker(check_local_outside.clone());
                            let mut count = 0;
                            while check_local_outside.get().is_none() {
                                // a precaution to free the UI from the freeze after 3s if something wrong happens with the check and it get stuck.
                                if count >= 300 {break}
                                // wait just a little bit with the UI freezing, it should take under 100ms which is too short to be annoying.
                                sleep!(10);
                                count += 1;
                            }
                            if let Some(check) = check_local_outside.get() {
                                match check {
                                    CheckLocalOutsideNode::Valid(rpc_port, zmq_port) => {
                                        // show window prompt to ask the user if they want to use the Node outside Gupax.
                                        // But the prompt will only come with the next refresh of frames.
                                        warn!("A monero Node is already running outside of Gupax and can be used for p2pool");
                                        self.error_state.set(NODE_START_DETECT_VALID,ErrorFerris::Cute,ErrorButtons::UseDetectedLocalNode((*rpc_port, *zmq_port)));
                                        // the start will start from the prompt
                                    }
                                    CheckLocalOutsideNode::NonValid => {
                                        // show window with error explaining a node is running but can be used
                                        error!("A monero Node is already running outside of Gupax and can not be used for p2pool");
                                        self.error_state.set(NODE_START_DETECT_NON_VALID,ErrorFerris::Oops,ErrorButtons::Okay);
                                    }
                                    CheckLocalOutsideNode::None => {
                                        // No running local outside node, nothing special to do. Start normally.
                                        self.launch_node(NodeLaunch::Start);
                                    }
                                    }
                                } else {
                                    // if for some reason we were stuck for 3s, we go back to process_running check
                                    if name.is_process_running(&mut self.helper.lock().unwrap().sys_info.lock().unwrap())  {
                            error!("Process already running outside: {}", name.log_name());
                            self.error_state.set(
                                PROCESS_OUTSIDE,
                                ErrorFerris::Error,
                                ErrorButtons::Okay,
                            );
                                } else {
                                        self.launch_node(NodeLaunch::Start);
                                    }
                                }
                                },
                            ProcessName::P2pool => {
                            // check if button to use local node is checked and if the local node is running
                            // It prevents starting p2pool if the node is not ready
                            // It is much clearer for the user what the issue is than trying to debug the terminal output.
                            // Still allow the user to continue if the issue is that the node is syncing.
                            // Could also be used with a remote node if we make a request
                            if self.state.p2pool.uses_local_node() && self.node.lock().unwrap().state == ProcessState::Syncing {
                                warn!("Trying to start P2Pool with an unsynced Node");
                                self.error_state.set(
                                    "P2Pool needs a fully synced Node.\nThe one selected is not. You can continue to start P2Pool but it won't be ready until the Node is synced".to_string(),
                                    ErrorFerris::Cute,
                                    ErrorButtons::UseNonSyncedNode,
                                );
                                break 'start;
                            }
                            else if self.state.p2pool.uses_local_node() && self.node.lock().unwrap().state != ProcessState::Alive {
                                error!("P2Pool needs {node} to start because the button \"{P2POOL_USE_LOCAL_NODE_BUTTON}\" is checked, but {node} was not ready", node = ProcessName::Node);
                                self.error_state.set(
                                    format!("P2Pool needs a local Node to be alive and well. Check the Node tab to start one or uncheck the button \"{P2POOL_USE_LOCAL_NODE_BUTTON}\""),
                                    ErrorFerris::Error,
                                    ErrorButtons::Okay,
                                );
                                break 'start;
                            }
                            Helper::start_p2pool(
                                &self.helper,
                                &self.state.p2pool,
                                &self.state.node,
                                &self.state.gupax.absolute_p2pool_path,
                                &self.backup_hosts.clone(),
                                false,
                                &self.crawler
                            )
                            },

                            ProcessName::Xmrig => {
                                    self.xmrig_threads.start(self.state.xmrig.current_threads, &self.xmrig);
                                    Helper::start_xmrig(
                                        &self.helper,
                                        &self.state.xmrig,
                                        &self.state.p2pool,
                                        &self.state.gupax.absolute_p2pool_path,
                                        &self.state.xmrig_proxy,
                                        &self.state.gupax.absolute_xmrig_path,
                                    );
                            }

                            ProcessName::XmrigProxy => Helper::start_xp(
                                &self.helper,
                                &self.state.xmrig_proxy,
                                &self.state.p2pool,
                                &self.state.gupax.absolute_p2pool_path,
                                &self.state.gupax.absolute_xp_path,
                            ),
                            ProcessName::Xvb => Helper::start_xvb(
                                &self.helper,
                                &self.state.xvb,
                                &self.state.p2pool,
                                &self.state.gupax.absolute_p2pool_path,
                                &self.state.xmrig,
                                &self.state.xmrig_proxy,
                            ),
                        }
                    }
                }
                actions.separator();
                actions.button(false, Button::new("⏹")).on_disabled_hover_text_in_view(stop_msg);
                actions.separator();
                actions.button(false, Button::new("⟲")).on_disabled_hover_text_in_view(restart_msg);
            }
            actions.widths
        });
        row.inner.plus(margin)
    }
    fn submenu(&mut self, buttons: &mut BarButtons) {
        let state = &mut self.state;
        let (simple, hover_text) = match self.tab {
            Tab::About => return,
            Tab::Settings => return Self::enum_submenu(&mut state.gupax.submenu, buttons),
            Tab::Status => return Self::enum_submenu(&mut state.status.submenu, buttons),
            Tab::P2pool => return Self::enum_submenu(&mut state.p2pool.submenu, buttons),
            Tab::Node => (&mut state.node.simple, (NODE_SIMPLE, NODE_ADVANCED)),
            Tab::Xmrig => (&mut state.xmrig.simple, (XMRIG_SIMPLE, XMRIG_ADVANCED)),
            Tab::XmrigProxy => {
                let hover_text = (XMRIG_PROXY_SIMPLE, XMRIG_PROXY_ADVANCED);
                (&mut state.xmrig_proxy.simple, hover_text)
            }
            Tab::Xvb => (&mut state.xvb.simple, (XVB_SIMPLE, XVB_ADVANCED)),
        };
        let clicked = Self::simple_advanced_submenu(buttons, simple, hover_text);
        if clicked && self.tab == Tab::Xvb {
            self.xvb_api.lock().unwrap().runtime_mode = XvbMode::from(&self.state.xvb);
        }
    }
    fn enum_submenu<S: Submenu>(state_submenu: &mut S, buttons: &mut BarButtons) {
        let variants = S::iter();
        let nb_variants = variants.len();
        for (nb, variant) in variants.enumerate() {
            let selected = *state_submenu == variant;
            if buttons
                .button(true, Button::selectable(selected, variant.to_string()))
                .on_hover_text(variant.hover_text())
                .clicked()
            {
                *state_submenu = variant;
            }
            if nb != nb_variants - 1 {
                buttons.separator();
            }
        }
    }

    fn simple_advanced_submenu(
        buttons: &mut BarButtons,
        simple: &mut bool,
        hover_text: (&str, &str),
    ) -> bool {
        let mut clicked = false;
        if buttons
            .button(true, Button::selectable(*simple, "Simple"))
            // .selectable_label(*value, "Simple")
            .on_hover_text(hover_text.0)
            .clicked()
        {
            *simple = true;
            clicked = true;
        }
        buttons.separator();
        if buttons
            .button(true, Button::selectable(!*simple, "Advanced"))
            // .selectable_label(*value, "Advanced")
            .on_hover_text(hover_text.1)
            .clicked()
        {
            *simple = false;
            clicked = true;
        }
        clicked
    }
    fn submenu_save_reset(
        &mut self,
        flex: &mut FlexInstance,
        key: &KeyPressed,
        height: f32,
        line: BarLine,
    ) -> Widths {
        // Buttons with short texts get the same width.
        let size = [height * 2.2, height];
        let (group, margin) = group_frame(flex, line == BarLine::Full);
        let row = flex.add_flex(group, Flex::horizontal().w_full(), |flex| {
            let mut buttons = BarButtons::new(flex, size, line);
            if self.tab != Tab::About {
                self.submenu(&mut buttons);
                buttons.separator();
            }
            self.save_reset_ui(&mut buttons, key);
            buttons.widths
        });
        row.inner.plus(margin)
    }

    fn save_reset_ui(&mut self, buttons: &mut BarButtons, key: &KeyPressed) {
        let save = buttons.button(self.diff, Button::new("Save"));
        let save = save.on_hover_text("Save changes");
        if save.clicked() || key.is_s() && self.diff {
            match State::save(&mut self.state, &self.state_path) {
                Ok(_) => {
                    let mut og = self.og.lock().unwrap();
                    og.status = self.state.status.clone();
                    og.gupax = self.state.gupax.clone();
                    og.node = self.state.node.clone();
                    og.p2pool = self.state.p2pool.clone();
                    og.xmrig = self.state.xmrig.clone();
                    og.xmrig_proxy = self.state.xmrig_proxy.clone();
                    og.xvb = self.state.xvb.clone();
                }
                Err(e) => {
                    self.error_state.set(
                        format!("State file: {e}"),
                        ErrorFerris::Error,
                        ErrorButtons::Okay,
                    );
                }
            };
            match Node::save(&self.node_vec, &self.node_path) {
                Ok(_) => self.og_node_vec.clone_from(&self.node_vec),
                Err(e) => self.error_state.set(
                    format!("Node list: {e}"),
                    ErrorFerris::Error,
                    ErrorButtons::Okay,
                ),
            };
            match Pool::save(&self.pool_vec, &self.pool_path) {
                Ok(_) => self.og_pool_vec.clone_from(&self.pool_vec),
                Err(e) => self.error_state.set(
                    format!("Pool list: {e}"),
                    ErrorFerris::Error,
                    ErrorButtons::Okay,
                ),
            };
        }
        buttons.separator();
        let reset = buttons.button(self.diff, Button::new("Reset"));
        let reset = reset.on_hover_text("Reset changes");
        if reset.clicked() || key.is_r() && self.diff {
            let og = self.og.lock().unwrap().clone();
            self.state.status = og.status;
            self.state.gupax = og.gupax;
            self.state.node = og.node;
            self.state.p2pool = og.p2pool;
            self.state.xmrig = og.xmrig;
            self.state.xmrig_proxy = og.xmrig_proxy;
            self.state.xvb = og.xvb;
            self.gupax_p2pool_api
                .lock()
                .unwrap()
                .observers
                .clone_from(&self.state.p2pool.observers);
            self.node_vec.clone_from(&self.og_node_vec);
            self.pool_vec.clone_from(&self.og_pool_vec);
        }
    }
    pub fn start_ready(&self, state: &ProcessStateGui) -> Result<(), String> {
        // custom check and var
        let name = state.name;
        let path = match name {
            ProcessName::Node => {
                // check path of DB valid, empty valid.
                if !self.state.node.path_db.is_empty()
                    && !Gupax::path_is_dir(&self.state.node.path_db)
                {
                    return Err(format!("Error: {NODE_DB_DIR}"));
                }
                &self.state.gupax.node_path
            }
            ProcessName::P2pool => {
                // check if p2pool address is valid.
                if !Regexes::addr_ok(&self.state.p2pool.address) {
                    return Err(format!("Error: {P2POOL_ADDRESS}"));
                }
                if self.state.p2pool.subaddress_given_wrong() {
                    return Err(format!("Error: {P2POOL_SUBADDRESS}"));
                }
                if self.state.p2pool.lacks_remote_node() {
                    return Err("Error: no Node for p2pool has been found.\nClick on the button to start finding one or check your connection.\nOtherwise you can use a local Node instead".to_string());
                }
                // check if a local node is not running and the button is checked
                // if self.state.p2pool.local_node &&
                &self.state.gupax.p2pool_path
            }
            ProcessName::Xmrig => &self.state.gupax.xmrig_path,
            ProcessName::XmrigProxy => &self.state.gupax.xmrig_proxy_path,
            ProcessName::Xvb => {
                if !Regexes::addr_ok(&self.state.p2pool.address) {
                    return Err(format!("Error: {XVB_NOT_CONFIGURED}"));
                }
                ""
            }
        };
        // check path of binary except for XvB
        if name != ProcessName::Xvb {
            if path.is_empty() {
                return Err(name.msg_binary_path_empty().to_string());
            }
            if !Gupax::path_is_file(path) {
                return Err(name.msg_binary_path_not_file().to_string());
            }
            if !crate::components::update::check_binary_path(path, name) {
                return Err(name.msg_binary_path_invalid().to_string());
            }
            if !Gupax::path_is_executable(path) {
                return Err(name.msg_binary_path_not_executable().to_string());
            }
        }
        Ok(())
    }
}

// While a process starts or stops, only a cancelable start takes a Stop.
fn waiting_actions(
    actions: &mut BarButtons,
    process: &ProcessStateGui,
    stop_key: bool,
    stop: impl FnOnce(),
) {
    actions
        .button(false, Button::new("▶"))
        .on_disabled_hover_text_in_view(process.run_middle_msg());
    actions.separator();
    let button = actions
        .button(process.cancelable, Button::new("⏹"))
        .on_hover_text(format!("Stop {}", process.name))
        .on_disabled_hover_text_in_view(process.run_middle_msg());
    if button.clicked() || process.cancelable && stop_key {
        stop();
    }
    actions.separator();
    actions
        .button(false, Button::new("⟲"))
        .on_disabled_hover_text_in_view(process.run_middle_msg());
}

const MAX_BUTTON_WIDTH: f32 = 170.0;

// How the groups of the bar share its width.
#[derive(Clone, Copy, PartialEq)]
enum BarLine {
    // One line per group.
    Stacked,
    // One line that the buttons fill.
    Full,
    // One line with free space: the buttons have their maximum width.
    Wide,
}

// The widths of a part of the bar on one line, with the smallest and with the largest buttons.
#[derive(Clone, Copy, Default)]
struct Widths {
    least: f32,
    most: f32,
}

impl Widths {
    fn plus(self, width: f32) -> Self {
        Self {
            least: self.least + width,
            most: self.most + width,
        }
    }
}

// The buttons of a group, with what stands between them.
struct BarButtons<'f, 'a> {
    flex: &'f mut FlexInstance<'a>,
    // Smallest size of a button.
    size: [f32; 2],
    line: BarLine,
    widths: Widths,
}

impl<'f, 'a> BarButtons<'f, 'a> {
    fn new(flex: &'f mut FlexInstance<'a>, size: [f32; 2], line: BarLine) -> Self {
        let widths = Widths::default();
        Self {
            flex,
            size,
            line,
            widths,
        }
    }

    fn button(&mut self, enabled: bool, button: Button) -> Response {
        let item = match self.line {
            BarLine::Wide => FlexItem::new().min_size([MAX_BUTTON_WIDTH, self.size[1]]),
            _ => FlexItem::new().grow(1.0).min_size(self.size),
        };
        let response = self.flex.add(item.enabled(enabled), button);
        let width = response.intrinsic_size().map_or(0.0, |size| size.x);
        // egui_flex lays a widget out one point wider than its own width.
        let least = (width + 1.0).max(self.size[0]);
        self.add_widths(least, least.max(MAX_BUTTON_WIDTH));
        response
    }

    fn separator(&mut self) {
        let size = [0.0, self.size[1]];
        let separator = |ui: &mut Ui| ui.add_sized(size, Separator::default());
        let separator = self.flex.add_ui(FlexItem::new(), separator);
        let width = separator.inner.rect.width();
        self.add_widths(width, width);
    }

    // Content that keeps its width.
    fn fixed(&mut self, content: impl FnOnce(&mut Ui)) {
        let row = |ui: &mut Ui| ui.horizontal(content).response;
        let row = self.flex.add_ui(FlexItem::new(), row);
        let width = row.inner.rect.width();
        self.add_widths(width, width);
    }

    fn add_widths(&mut self, least: f32, most: f32) {
        if self.widths.least > 0.0 {
            self.widths = self.widths.plus(self.flex.ui().spacing().item_spacing.x);
        }
        self.widths.least += least;
        self.widths.most += most;
    }
}

// A group of the bar in its frame. Returns its widths on one line.
fn bar_group(flex: &mut FlexInstance, content: impl FnOnce(&mut Ui)) -> Widths {
    let (group, margin) = group_frame(flex, false);
    let group = flex.add_ui(group, |ui| ui.horizontal(content).response);
    Widths::default().plus(group.inner.rect.width() + margin)
}

// The frame of a group, and the width of its margins. Groups that grow share the free width of
// the line.
fn group_frame(flex: &mut FlexInstance, grows: bool) -> (FlexItem<'static>, f32) {
    let margin = group_margin(flex.ui());
    let group = FlexItem::new().frame(Frame::group(flex.ui().style()));
    let group = if grows { group.grow(1.0) } else { group };
    (group, margin)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::panels::tests::{app, context};
    use crate::helper::{Process, ProcessSignal};
    use std::cell::Cell;
    use std::path::PathBuf;

    // Draws the buttons of a waiting `process`, with the Stop key pressed or not. Returns whether
    // the process was stopped, and the width of the buttons.
    fn waiting(process: &Process, stop_key: bool) -> (bool, f32) {
        let process = ProcessStateGui::new(process);
        let stopped = Cell::new(false);
        let width = Cell::new(0.0);
        Context::default()
            .run_ui(RawInput::default(), |ui| {
                Flex::horizontal().show(ui, |flex| {
                    let mut actions = BarButtons::new(flex, [10.0, 10.0], BarLine::Full);
                    waiting_actions(&mut actions, &process, stop_key, || stopped.set(true));
                    width.set(actions.widths.least);
                });
            })
            .drop_without_applying_deltas();
        (stopped.get(), width.get())
    }

    fn stopped_by_key(process: &Process) -> bool {
        waiting(process, true).0
    }

    fn starting(name: ProcessName) -> Process {
        let mut process = Process::new(name, String::new(), PathBuf::new());
        process.state = ProcessState::Middle;
        process
    }

    #[test]
    fn a_node_whose_rpc_stopped_answering_is_shown_in_red() {
        let mut node = Process::new(ProcessName::Node, String::new(), PathBuf::new());
        node.state = ProcessState::Unresponsive;
        let look = crate::app::App::status_look(&ProcessStateGui::new(&node));
        assert_eq!(look, (RED, NODE_UNRESPONSIVE));
    }

    #[test]
    fn an_xvb_whose_pool_stopped_answering_is_shown_in_orange() {
        let mut xvb = Process::new(ProcessName::Xvb, String::new(), PathBuf::new());
        xvb.state = ProcessState::Unresponsive;
        let look = crate::app::App::status_look(&ProcessStateGui::new(&xvb));
        assert_eq!(look, (ORANGE, XVB_PUBLIC_ONLY));
    }

    #[test]
    fn a_stop_cancels_the_start_of_xmrig() {
        assert!(stopped_by_key(&starting(ProcessName::Xmrig)));
    }

    #[test]
    fn a_stop_cancels_the_start_of_a_restarted_xmrig() {
        let mut xmrig = starting(ProcessName::Xmrig);
        xmrig.state = ProcessState::Waiting;
        xmrig.signal = ProcessSignal::Restart;
        xmrig.set_starting();
        assert!(stopped_by_key(&xmrig));
    }

    #[test]
    fn the_stop_key_keeps_the_buttons_of_a_starting_xmrig() {
        let xmrig = starting(ProcessName::Xmrig);
        assert_eq!(waiting(&xmrig, true).1, waiting(&xmrig, false).1);
    }

    #[test]
    fn a_stop_waits_for_the_start_of_another_process() {
        assert!(!stopped_by_key(&starting(ProcessName::P2pool)));
    }

    #[test]
    fn a_stop_waits_for_a_stop_in_progress() {
        let mut xmrig = starting(ProcessName::Xmrig);
        xmrig.signal = ProcessSignal::Stop;
        assert!(!stopped_by_key(&xmrig));
    }

    #[test]
    fn restart_of_a_node_bound_outside_this_machine_waits_for_the_warning() {
        let mut app = app();
        app.tab = Tab::Node;
        app.state.node.simple = false;
        app.state.node.api_ip = "192.168.1.6".to_string();
        app.node.lock().unwrap().state = ProcessState::Alive;
        let ctx = context();
        let bottom = |app: &mut crate::app::App, events| {
            let states = ProcessStatesGui::new(app);
            let input = RawInput {
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                app.bottom_panel(ui, &KeyPressed::None, false, &states)
            });
            let tree = output.platform_output.accesskit_update.take().unwrap();
            output.drop_without_applying_deltas();
            tree
        };
        let tree = bottom(&mut app, Vec::new());
        bottom(&mut app, vec![crate::app::click_on(&tree, "⟲")]);
        let warning = ErrorButtons::ConfirmExternalBind(NodeLaunch::Restart);
        assert_eq!(app.error_state.buttons, warning);
        assert_eq!(app.node.lock().unwrap().signal, ProcessSignal::None);
    }

    // Whether the Restart button of the Node is enabled, in a frame where `key` is pressed.
    fn restart_enabled(app: &mut crate::app::App, key: KeyPressed) -> bool {
        let ctx = context();
        let states = ProcessStatesGui::new(app);
        let mut output = ctx.run_ui(RawInput::default(), |ui| {
            app.bottom_panel(ui, &key, false, &states)
        });
        let tree = output.platform_output.accesskit_update.take().unwrap();
        output.drop_without_applying_deltas();
        (tree.nodes.iter())
            .find(|(_, node)| {
                node.role() == egui::accesskit::Role::Button && node.label() == Some("⟲")
            })
            .map(|(_, node)| !node.is_disabled())
            .unwrap()
    }

    #[test]
    fn restart_is_disabled_for_a_node_that_gupax_did_not_start() {
        let mut app = app();
        app.tab = Tab::Node;
        app.state.node.simple = false;
        app.state.node.api_ip = "192.168.1.6".to_string();
        app.node.lock().unwrap().state = ProcessState::Alive;
        assert!(restart_enabled(&mut app, KeyPressed::None));
        app.node.lock().unwrap().external = true;
        assert!(!restart_enabled(&mut app, KeyPressed::None));
        // A restart of this node opens the warning of the bind outside this machine.
        assert!(!restart_enabled(&mut app, KeyPressed::Up));
        assert!(!app.error_state.error);
    }
}
