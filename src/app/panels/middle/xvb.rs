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

use crate::helper::xvb::algorithm::{ManualDonationLevel, XvbModeChoice};
use crate::miscs::DisabledHover;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use egui::{Image, RichText, Slider, TextStyle, Ui};
use log::debug;
use readable::num::Float;
use readable::up::Uptime;

use crate::app::panels::lines::{group_margin, item_lines};
use crate::app::panels::middle::common::console::ConsolePage;
use crate::app::panels::middle::common::console::console;
use crate::app::panels::middle::common::header_tab::header_tab;
use crate::app::panels::sections::{Columns, Section, list_area, row, slider_row, value_buttons};
use crate::helper::ProcessName;
use crate::helper::xvb::PubXvbApi;
use crate::helper::xvb::algorithm::{ManualDonationMetric, XvbMode};
use crate::miscs::width_txt;
use crate::miscs::{height_txt_before_button, wrapped};
use crate::utils::constants::{
    ORANGE, XVB_DONATED_1H_FIELD, XVB_DONATED_24H_FIELD, XVB_DONATION_LEVEL_DONOR_HELP,
    XVB_DONATION_LEVEL_MEGA_DONOR_HELP, XVB_DONATION_LEVEL_VIP_DONOR_HELP,
    XVB_DONATION_LEVEL_WHALE_DONOR_HELP, XVB_FAILURE_FIELD, XVB_HERO_SELECT,
    XVB_MANUAL_SLIDER_MANUAL_P2POOL_HELP, XVB_MANUAL_SLIDER_MANUAL_XVB_HELP,
    XVB_MODE_MANUAL_DONATION_LEVEL_HELP, XVB_MODE_MANUAL_P2POOL_HELP, XVB_MODE_MANUAL_XVB_HELP,
    XVB_ROUND_TYPE_FIELD, XVB_TIMEFRAME, XVB_URL_RULES, XVB_WINNER_FIELD,
};
use crate::utils::regex::Regexes;
use crate::{XVB_MINING_ON_FIELD, XVB_P2POOL_BUFFER, XVB_SIDECHAIN};
use crate::{
    constants::{BYTES_XVB, SPACE},
    utils::constants::XVB_URL,
};

impl crate::disk::state::Xvb {
    #[inline(always)] // called once
    #[allow(clippy::too_many_arguments)]
    pub fn show(
        &mut self,
        address: &str,
        ui: &mut egui::Ui,
        api: &Arc<Mutex<PubXvbApi>>,
        is_alive: bool,
    ) {
        // logo and website link
        let logo = Some(Image::from_bytes("bytes:/xvb.png", BYTES_XVB));
        header_tab(
            ui,
            logo,
            &[
                ("XMRvsBEAST", XVB_URL, ""),
                (
                    "Rules",
                    XVB_URL_RULES,
                    "Click here to read the rules and understand how the raffle works.",
                ),
                ("FAQ", "https://xmrvsbeast.com/p2pool/faq.html", ""),
            ],
            None,
            true,
        );
        ui.vertical(|ui| {
            // console output for log
            debug!("XvB Tab | Rendering [Console]");
            let mut page = ConsolePage::new(ui, !self.simple);
            let console_height = page.console_height(&mut self.console_height);
            page.console.group(|ui| {
                let text = &api.lock().unwrap().output;
                console(ui, text, console_height, ProcessName::Xvb, false);
            });
            let page_ui = ui;
            let ui = page.settings();
            self.settings_and_statistics(ui, address, api, is_alive);
            page.end(page_ui);
        });
    }

    fn settings_and_statistics(
        &mut self,
        ui: &mut Ui,
        address: &str,
        api: &Mutex<PubXvbApi>,
        is_alive: bool,
    ) {
        if self.simple {
            Section::new("Donation").show(ui, |ui| {
                let hero = ui.checkbox(&mut self.simple_hero_mode, "Hero Mode");
                if hero.on_hover_text(XVB_HERO_SELECT).clicked() {
                    api.lock().unwrap().runtime_mode = XvbMode::from(&*self);
                }
            });
        } else {
            let mut columns = Columns::new(ui);
            columns.section(0, Section::new("Donation"), |ui| self.donation(ui, api));
            columns.section(1, Section::new("Algorithm"), |ui| self.algorithm(ui, api));
            columns.end(ui);
        }

        // need to warn the user if no address is set in p2pool tab
        if !Regexes::addr_ok(address) {
            debug!("XvB Tab | Rendering warning text");
            ui.label(wrapped(ui, RichText::new(NO_ADDRESS).color(ORANGE)));
        }
        ui.add_space(SPACE);
        ui.add_enabled_ui(is_alive, |ui| statistics(ui, &api.lock().unwrap()));
    }

    fn donation(&mut self, ui: &mut Ui, api: &Mutex<PubXvbApi>) {
        let mut changed = row(ui, "Mode", |ui| self.mode_list(ui));
        let manual = match self.mode {
            XvbModeChoice::ManualXvb => Some((
                "For XvB",
                &mut self.manual_xvb_donation_metric,
                &mut self.manual_xvb_slider_amount,
                XVB_MANUAL_SLIDER_MANUAL_XVB_HELP,
            )),
            XvbModeChoice::ManualP2pool => Some((
                "For P2Pool",
                &mut self.manual_p2pool_donation_metric,
                &mut self.manual_p2pool_slider_amount,
                XVB_MANUAL_SLIDER_MANUAL_P2POOL_HELP,
            )),
            _ => None,
        };
        if let Some((name, metric, amount, help)) = manual {
            changed |= manual_amount(ui, name, metric, amount, help);
        }
        if self.mode == XvbModeChoice::ManualDonationLevel {
            changed |= row(ui, "Level", |ui| self.level_buttons(ui));
        }
        if changed {
            api.lock().unwrap().runtime_mode = XvbMode::from(&*self);
        }
    }

    // Returns whether the user picked a mode.
    fn mode_list(&mut self, ui: &mut Ui) -> bool {
        let modes = [
            (XvbModeChoice::Auto, None),
            (XvbModeChoice::Hero, Some(XVB_HERO_SELECT)),
            (XvbModeChoice::ManualXvb, Some(XVB_MODE_MANUAL_XVB_HELP)),
            (
                XvbModeChoice::ManualP2pool,
                Some(XVB_MODE_MANUAL_P2POOL_HELP),
            ),
            (
                XvbModeChoice::ManualDonationLevel,
                Some(XVB_MODE_MANUAL_DONATION_LEVEL_HELP),
            ),
        ];
        let line = height_txt_before_button(ui, &TextStyle::Button) + ui.spacing().item_spacing.y;
        let mut picked = false;
        list_area(ui, &self.mode.to_string(), |ui, width| {
            let list = egui::ComboBox::from_id_salt("xvb_mode")
                .width(width)
                .truncate()
                .height(modes.len() as f32 * line)
                .selected_text(self.mode.to_string())
                .show_ui(ui, |ui| {
                    for (mode, help) in modes {
                        let text = mode.to_string();
                        let choice = ui.selectable_value(&mut self.mode, mode, text);
                        picked |= choice.clicked();
                        if let Some(help) = help {
                            choice.on_hover_text(help);
                        }
                    }
                });
            list.response
        });
        picked
    }

    // Returns whether the user picked a level.
    fn level_buttons(&mut self, ui: &mut Ui) -> bool {
        use ManualDonationLevel::{Donor, DonorMega, DonorVIP, DonorWhale};
        let level = |level: ManualDonationLevel, help| (level.to_string(), level, help);
        let levels = [
            level(Donor, XVB_DONATION_LEVEL_DONOR_HELP),
            level(DonorVIP, XVB_DONATION_LEVEL_VIP_DONOR_HELP),
            level(DonorWhale, XVB_DONATION_LEVEL_WHALE_DONOR_HELP),
            level(DonorMega, XVB_DONATION_LEVEL_MEGA_DONOR_HELP),
        ];
        let levels = levels.each_ref();
        let [donor, vip, whale, mega] =
            levels.map(|(text, level, help)| (level.clone(), text.as_str(), *help));
        let selected = &mut self.manual_donation_level;
        value_buttons(ui, selected, &[&[donor, vip], &[whale, mega]])
    }

    fn algorithm(&mut self, ui: &mut Ui, api: &Mutex<PubXvbApi>) {
        let buffer_used = matches!(self.mode, XvbModeChoice::Auto | XvbModeChoice::Hero);
        ui.add_enabled_ui(buffer_used, |ui| {
            let buffer = &mut self.algo_config.p2pool_buffer;
            let slider = Slider::new(buffer, -100..=100).suffix("%");
            if slider_row(ui, "P2Pool buffer", XVB_P2POOL_BUFFER, slider).changed() {
                api.lock().unwrap().algo_config.p2pool_buffer = *buffer;
            }
        })
        .response
        .on_disabled_hover_text_in_view(XVB_P2POOL_BUFFER);

        let minutes = &mut self.manual_timeframe_minutes;
        let slider = Slider::new(minutes, 1..=30).suffix("mn");
        if slider_row(ui, "Decision timeframe", XVB_TIMEFRAME, slider).changed() {
            self.algo_config.timeframe = Duration::from_mins((*minutes).into());
            api.lock().unwrap().algo_config.timeframe = self.algo_config.timeframe;
        }

        // p2pool sidechain HR or stratum data
        let watch = &mut self.algo_config.p2pool_watch_sidechain;
        let checkbox = ui.checkbox(watch, "Watch P2Pool Sidechain HR");
        if checkbox.on_hover_text(XVB_SIDECHAIN).clicked() {
            api.lock().unwrap().algo_config.p2pool_watch_sidechain = *watch;
        }
    }
}

const NO_ADDRESS: &str = "You don't have any payout address set in the P2pool Tab ! XvB process needs one to function properly.";

fn statistics(ui: &mut Ui, api: &PubXvbApi) {
    let stats = &api.stats_priv;
    let donated = |average: f32| format!("{} kH/s", Float::from_3((average / 1000.0).into()));
    let failures = stats.fails.to_string();
    let (hour, day) = (donated(stats.donor_1hr_avg), donated(stats.donor_24hr_avg));
    let round = stats.round_participate.as_ref();
    let round_name = round.map_or("None".to_string(), |round| round.to_string());
    let winner = if stats.win_current {
        "You are Winning the round !"
    } else {
        "You are not the winner"
    };
    let pool = api.current_pool.as_ref();
    let pool = pool.map_or("No where".to_string(), |pool| pool.to_string());
    let time = Uptime::from(stats.time_switch_pool).to_string();
    let boxes = vec![
        StatBox::new(vec![XVB_FAILURE_FIELD, &failures]),
        StatBox::new(vec![XVB_DONATED_1H_FIELD, &hour]),
        StatBox::new(vec![XVB_DONATED_24H_FIELD, &day]),
        StatBox {
            enabled: round.is_some(),
            disabled_help: "You do not yet have a share in the PPLNS Window.",
            ..StatBox::new(vec![XVB_ROUND_TYPE_FIELD, &round_name])
        },
        StatBox::new(vec![XVB_WINNER_FIELD, winner]),
        StatBox {
            help: &stats.msg_indicator,
            disabled_help: "Algorithm is not running.",
            ..StatBox::new(vec![XVB_MINING_ON_FIELD, &pool, &time])
        },
    ];
    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
    let boxes = boxes.into_iter().map(|stat| (stat.least_width(ui), stat));
    let boxes = boxes.collect();
    item_lines(ui, boxes, |ui, width, stat| stat.show(ui, width));
}

// The rows of a manual mode: its unit, then its amount. Returns whether the user changed one of
// them.
fn manual_amount(
    ui: &mut Ui,
    name: &str,
    metric: &mut ManualDonationMetric,
    amount: &mut f32,
    help: &str,
) -> bool {
    let units = [
        (ManualDonationMetric::Hash, "Hash", ""),
        (ManualDonationMetric::Kilo, "Kilo", ""),
        (ManualDonationMetric::Mega, "Mega", ""),
    ];
    let unit = row(ui, "Unit", |ui| value_buttons(ui, metric, &[&units]));
    let slider = Slider::new(amount, 0.0..=1000.0).max_decimals(3);
    // The settings of the column keep their place when the unit gets longer.
    let unit_shown = format!("[{metric}]");
    let amount = slider_row(ui, &format!("{name} {unit_shown:<6}"), help, slider);
    unit | amount.changed()
}

// A box with centered `lines`, which show `help` on hover.
struct StatBox<'a> {
    lines: Vec<&'a str>,
    enabled: bool,
    help: &'a str,
    disabled_help: &'a str,
}

impl<'a> StatBox<'a> {
    fn new(lines: Vec<&'a str>) -> Self {
        Self {
            lines,
            enabled: true,
            help: "",
            disabled_help: "",
        }
    }

    fn least_width(&self, ui: &Ui) -> f32 {
        let lines = self.lines.iter();
        let widths = lines.map(|line| width_txt(ui, line, &TextStyle::Body));
        widths.fold(0.0, f32::max) + ui.spacing().item_spacing.x * 2.0 + group_margin(ui)
    }

    // Every box is as high as one of three lines.
    fn show(self, ui: &mut Ui, width: f32) {
        let line = ui.text_style_height(&TextStyle::Body) + ui.spacing().item_spacing.y;
        let stat = ui.add_enabled_ui(self.enabled, |ui| {
            ui.group(|ui| {
                ui.set_width(width - group_margin(ui));
                ui.set_height(line * 3.0 + SPACE * 2.0);
                ui.vertical_centered(|ui| {
                    ui.add_space(SPACE + line * (3 - self.lines.len()) as f32 / 2.0);
                    for line in self.lines {
                        let line = ui.label(line);
                        if !self.help.is_empty() {
                            line.on_hover_text_at_pointer(self.help);
                        }
                    }
                });
            });
        });
        if !self.disabled_help.is_empty() {
            stat.response
                .on_disabled_hover_text_in_view(self.disabled_help);
        }
    }
}
