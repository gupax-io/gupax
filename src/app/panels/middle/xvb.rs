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

use egui::{Align, Button, Image, RadioButton, RichText, Slider, TextStyle, Ui};
use log::debug;
use readable::num::Float;
use readable::up::Uptime;
use strum::EnumCount;

use crate::app::panels::lines::{column_lines, group_margin, next_block};
use crate::app::panels::lines::{width_beside_slider, width_button, width_checkbox};
use crate::app::panels::middle::common::console::console;
use crate::app::panels::middle::common::header_tab::header_tab;
use crate::app::panels::middle::common::state_edit_field::LEAST_SLIDER;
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
            ui.group(|ui| {
                let text = &api.lock().unwrap().output;
                console(ui, text, &mut self.console_height, ProcessName::Xvb);
            });
            ui.add_space(SPACE);
            ui.horizontal(|ui| {

        // --------------------------- XVB Simple -------------------------------------------
        if self.simple {
            ui.add_space(SPACE);
            if ui.checkbox(&mut self.simple_hero_mode, "Hero Mode").on_hover_text(XVB_HERO_SELECT).clicked() {
                api.lock().unwrap().runtime_mode = XvbMode::from(&*self);
            }
        }
    });
        ui.add_space(SPACE);
         // --------------------------- XVB Advanced -----------------------------------------
                        let text_height = height_txt_before_button(ui, &TextStyle::Heading) * 1.4;
                ui.vertical(|ui| {
         if !self.simple {
            let line = ui.available_width() - group_margin(ui);

            ui.group(|ui| {
                ui.set_width(0.0);
                ui.vertical(|ui| {
                        ui.style_mut().override_text_valign = Some(Align::Center);
                        ui.set_height(0.0);
                        ui.set_height(0.0);
                        egui::ComboBox::from_label("").height(XvbMode::COUNT as f32 * (ui.text_style_height(&TextStyle::Button) + (ui.spacing().button_padding.y * 2.0) + ui.spacing().item_spacing.y))
                        .selected_text(self.mode.to_string())
                        .show_ui(ui, |ui| {
                                if ui.selectable_value(&mut self.mode, XvbModeChoice::Auto,
                                     XvbModeChoice::Auto.to_string()).clicked() {
                api.lock().unwrap().runtime_mode = XvbMode::from(&*self);
                                 }
                                if ui.selectable_value(&mut self.mode, XvbModeChoice::Hero,
                                     XvbModeChoice::Hero.to_string()).on_hover_text(XVB_HERO_SELECT).clicked() {
                api.lock().unwrap().runtime_mode = XvbMode::from(&*self);
                                 }
                                if ui.selectable_value(&mut self.mode, XvbModeChoice::ManualXvb,
                                     XvbModeChoice::ManualXvb.to_string())
                                .on_hover_text(XVB_MODE_MANUAL_XVB_HELP).clicked() {
                api.lock().unwrap().runtime_mode = XvbMode::from(&*self);
                            }
                                if ui.selectable_value(&mut self.mode, XvbModeChoice::ManualP2pool,
                                     XvbModeChoice::ManualP2pool.to_string())
                                .on_hover_text(XVB_MODE_MANUAL_P2POOL_HELP).clicked() {
                api.lock().unwrap().runtime_mode = XvbMode::from(&*self);
                            }
                                if ui.selectable_value(&mut self.mode, XvbModeChoice::ManualDonationLevel,
                                     XvbModeChoice::ManualDonationLevel.to_string())
                                .on_hover_text(XVB_MODE_MANUAL_DONATION_LEVEL_HELP).clicked() {
                api.lock().unwrap().runtime_mode = XvbMode::from(&*self);
                            }
                        });
                        let manual = match self.mode {
                            XvbModeChoice::ManualXvb => Some((
                                &mut self.manual_xvb_donation_metric,
                                &mut self.manual_xvb_slider_amount,
                                XVB_MANUAL_SLIDER_MANUAL_XVB_HELP,
                            )),
                            XvbModeChoice::ManualP2pool => Some((
                                &mut self.manual_p2pool_donation_metric,
                                &mut self.manual_p2pool_slider_amount,
                                XVB_MANUAL_SLIDER_MANUAL_P2POOL_HELP,
                            )),
                            _ => None,
                        };
                        if let Some((metric, amount, help)) = manual {
                            ui.add_space(SPACE);
                            if manual_amount(ui, [line, text_height], metric, amount, help) {
                                api.lock().unwrap().runtime_mode = XvbMode::from(&*self);
                            }
                            ui.add_space(SPACE);
                        }
                        if matches!(self.mode, XvbModeChoice::ManualDonationLevel) {
                            ui.add_space(SPACE);
                            let levels = [
                                (ManualDonationLevel::Donor, XVB_DONATION_LEVEL_DONOR_HELP),
                                (ManualDonationLevel::DonorVIP, XVB_DONATION_LEVEL_VIP_DONOR_HELP),
                                (ManualDonationLevel::DonorWhale, XVB_DONATION_LEVEL_WHALE_DONOR_HELP),
                                (ManualDonationLevel::DonorMega, XVB_DONATION_LEVEL_MEGA_DONOR_HELP),
                            ];
                            let width = |level: &ManualDonationLevel| width_checkbox(ui, &level.to_string(), &TextStyle::Body);
                            let levels = levels.map(|level| (width(&level.0), level));
                            ui.set_max_width(line);
                            column_lines(ui, levels.into(), |ui, (level, help)| {
                                let selected = self.manual_donation_level == level;
                                let radio = ui.add(RadioButton::new(selected, level.to_string())).on_hover_text(help);
                                if radio.clicked() {
                                    self.manual_donation_level = level;
                                    api.lock().unwrap().runtime_mode = XvbMode::from(&*self);
                                }
                                radio
                            });
            ui.add_space(SPACE);
                        }
                    });
                });


         ui.add_space(SPACE);
        let p2pool_buffer_enabled = matches!(self.mode, XvbModeChoice::Auto | XvbModeChoice::Hero);


         ui.horizontal_wrapped(|ui|{
            // allow user to modify the buffer for p2pool
            // button
            ui.add_enabled_ui(p2pool_buffer_enabled, |ui|{
 if ui.add_sized(
                [0.0 , text_height],
                egui::Slider::new(&mut self.algo_config.p2pool_buffer, -100..=100)
                .text("% P2Pool Buffer" )
            ).on_hover_text(XVB_P2POOL_BUFFER).changed() {
                api.lock().unwrap().algo_config.p2pool_buffer = self.algo_config.p2pool_buffer;
            }

            }).response.on_disabled_hover_text_in_view(XVB_P2POOL_BUFFER);

         ui.add_space(SPACE);
         // p2pool sidechain HR or stratum data
            next_block(ui, width_checkbox(ui, WATCH_SIDECHAIN, &TextStyle::Body));
            if ui.add_sized(
                [0.0, text_height],
                egui::Checkbox::new(&mut self.algo_config.p2pool_watch_sidechain, WATCH_SIDECHAIN)).on_hover_text(XVB_SIDECHAIN).clicked() {
                api.lock().unwrap().algo_config.p2pool_watch_sidechain = self.algo_config.p2pool_watch_sidechain;
            }
         });
         ui.horizontal(|ui|{
            // allow user to modify the buffer for p2pool
            // button
            if ui.add_sized(
                [0.0 , text_height],
                egui::Slider::new(&mut self.manual_timeframe_minutes, 1..=30).suffix("mn")
                .text("Decision timeframe")
            ).on_hover_text(XVB_TIMEFRAME).changed() {
                self.algo_config.timeframe = Duration::from_mins(self.manual_timeframe_minutes.into());
                api.lock().unwrap().algo_config.timeframe= self.algo_config.timeframe;
            }

            });

        }

        // need to warn the user if no address is set in p2pool tab
        if !Regexes::addr_ok(address) {
            debug!("XvB Tab | Rendering warning text");
                ui.horizontal_wrapped(|ui|{
            ui.label(wrapped(ui, RichText::new("You don't have any payout address set in the P2pool Tab ! XvB process needs one to function properly.")
                    .color(ORANGE)));
                });
        }
            // private stats
            ui.add_space(SPACE);
            ui.add_enabled_ui(is_alive, |ui| {
                let api = &api.lock().unwrap();
                let priv_stats = &api.stats_priv;
                let current_node = &api.current_pool;
                let style_height = ui.text_style_height(&TextStyle::Body);

        let width_column = ui.text_style_height(&TextStyle::Body) * 12.0;
        let height_column = 0.0;
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
            ui.horizontal_wrapped(|ui| {
                    // Failures
                    stat_box(ui, true, XVB_FAILURE_FIELD, &priv_stats.fails.to_string(), height_column);
                    stat_box(ui, true, XVB_DONATED_1H_FIELD,
                                        &[
                                            Float::from_3((priv_stats.donor_1hr_avg / 1000.0) as f64).to_string(),
                                            " kH/s".to_string(),
                                        ]
                                        .concat()
                        ,  height_column);
                    stat_box(ui, true, XVB_DONATED_24H_FIELD,
                                        &[
                                            Float::from_3((priv_stats.donor_24hr_avg / 1000.0) as f64).to_string(),
                                            " kH/s".to_string(),
                                        ]
                                        .concat()
                        ,  height_column);
                                 let round = match &priv_stats.round_participate {
                        Some(r) => r.to_string(),
                        None => "None".to_string(),
                    };
                    stat_box(ui, priv_stats.round_participate.is_some(), XVB_ROUND_TYPE_FIELD, &round, height_column)
                                .on_disabled_hover_text_in_view("You do not yet have a share in the PPLNS Window.",
                                );
                    stat_box(ui, true, XVB_WINNER_FIELD,
if priv_stats.win_current {
                                        "You are Winning the round !"
                                    } else {
                                        "You are not the winner"
                                    }
                        , height_column);
                });
                    ui.vertical(|ui| {
                        ui.group(|ui| {
                            ui.set_width(width_column);
                            ui.set_height(height_column);
                            ui.vertical_centered(|ui| {
                                ui.spacing_mut().item_spacing = [style_height / 2.0, style_height / 2.0].into();
                                ui.add_space(SPACE);
                                    ui.label(XVB_MINING_ON_FIELD)
                                        .on_hover_text_at_pointer(&priv_stats.msg_indicator);
                                    ui.label(
                                        current_node
                                            .as_ref()
                                            .map_or("No where".to_string(), |n| n.to_string()),
                                    )
                                    .on_hover_text_at_pointer(&priv_stats.msg_indicator);
                                    ui.label(Uptime::from(priv_stats.time_switch_pool).to_string())
                                        .on_hover_text_at_pointer(&priv_stats.msg_indicator)
                                })
                            });
                    })
                        .response
                        .on_disabled_hover_text_in_view("Algorithm is not running.");
                // indicators
                    })
                });
                    // currently mining on
                });
    }
}
const WATCH_SIDECHAIN: &str = "Watch P2Pool Sidechain HR";

// The unit and the amount of a manual mode, on one line. Returns whether the user changed one of
// them.
fn manual_amount(
    ui: &mut Ui,
    [width, height]: [f32; 2],
    metric: &mut ManualDonationMetric,
    amount: &mut f32,
    help: &str,
) -> bool {
    let units = [
        (ManualDonationMetric::Hash, "Hash"),
        (ManualDonationMetric::Kilo, "Kilo"),
        (ManualDonationMetric::Mega, "Mega"),
    ];
    let texts = units
        .iter()
        .map(|unit| width_button(ui, unit.1, &TextStyle::Body));
    let texts = texts.sum::<f32>() + ui.spacing().item_spacing.x * units.len() as f32;
    let room = width - texts - width_beside_slider(ui, "999.999", "KH/s");
    let widest = ui.text_style_height(&TextStyle::Button) * 18.0;
    ui.horizontal(|ui| {
        let mut changed = false;
        for (unit, text) in units {
            let button = Button::selectable(*metric == unit, text);
            if ui.add_sized([0.0, height], button).clicked() {
                *metric = unit;
                changed = true;
            }
        }
        ui.spacing_mut().slider_width = widest.min(room).max(LEAST_SLIDER);
        let slider = Slider::new(amount, 0.0..=1000.0).text(metric.to_string());
        let slider = ui.add_sized([ui.available_width(), height], slider.max_decimals(3));
        changed | slider.on_hover_text(help).changed()
    })
    .inner
}

fn stat_box(
    ui: &mut Ui,
    enabled: bool,
    title: &str,
    value: &str,
    column_height: f32,
) -> egui::Response {
    let texts = [title, value].map(|text| width_txt(ui, text, &TextStyle::Body));
    let width = texts[0].max(texts[1]) + ui.spacing().item_spacing.x * 2.0;
    next_block(ui, width + group_margin(ui));
    let stat = ui.vertical(|ui| {
        ui.add_enabled_ui(enabled, |ui| {
            ui.group(|ui| {
                ui.set_width(width);
                ui.set_height(column_height);
                ui.vertical_centered(|ui| {
                    ui.add_space(SPACE * 3.0);
                    ui.label(title);
                    ui.label(value);
                    ui.add_space(SPACE);
                });
            });
        })
    });
    stat.inner.response
}
