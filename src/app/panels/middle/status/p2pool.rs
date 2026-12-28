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

use crate::miscs::DisabledHover;
use std::sync::{Arc, Mutex};

use egui::{
    Button, Label, RichText, Slider, TextEdit, TextStyle, ViewportCommand,
    text::{CCursor, CCursorRange},
};
use egui_extras::DatePickerButton;
use jiff::{Timestamp, civil::Date, tz::TimeZone};
use readable::num::Unsigned;
use strum::{EnumCount, IntoEnumIterator};

use crate::{
    app::panels::lines::{group_margin, width_beside_slider, width_button},
    app::panels::lines::{next_separated_block, separated_gaps, value_lines, values_width},
    components::gupax::{FileType, FileWindow},
    disk::{
        gupax_p2pool_api::GupaxP2poolApi,
        state::{Gupax, Observer, P2poolChain, Status},
        status::{Hash, PayoutView},
    },
    helper::{p2pool::PubP2poolApi, payout_sync},
    miscs::width_txt,
    miscs::{height_txt_before_button, wrapped},
    utils::constants::*,
    utils::human::{HumanNumber, HumanTime},
};

impl Status {
    pub fn p2pool(
        &mut self,
        ui: &mut egui::Ui,
        gupax_p2pool_api: &Arc<Mutex<GupaxP2poolApi>>,
        p2pool_alive: bool,
        p2pool_api: &Arc<Mutex<PubP2poolApi>>,
        observers: &mut Vec<Observer>,
        file_window: &Arc<Mutex<FileWindow>>,
    ) {
        let mut api = gupax_p2pool_api.lock().unwrap();
        // let height = size.y;
        // let width = size.x;
        // let text = height / 25.0;
        // let log = height / 2.8;
        // Payout Text + PayoutView buttons
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
        ui.style_mut().override_text_style = Some(TextStyle::Body);
        let size_text = ui.text_style_height(&TextStyle::Body);
        let height = height_txt_before_button(ui, &TextStyle::Body);
        ui.vertical(|ui| {
            ui.group(|ui| {
                ui.horizontal_wrapped(|ui| {
                    let third = ui.available_width() / 3.0;
                    let payouts = format!("Total Payouts: {}", api.payout);
                    let xmr = format!("Total XMR: {}", api.xmr);
                    let texts = [&payouts, &xmr].map(|text| width_txt(ui, text, &TextStyle::Body));
                    let views: Vec<_> = PayoutView::iter().collect();
                    // Each block takes a third of the line, or the width of its text where only
                    // that fits the line.
                    let mut widths = texts.map(|text| text.max(third - SPACE * 4.0));
                    let mut least = third / 4.0 - SPACE;
                    let line = |widths: [f32; 2], least| {
                        let views = values_width(ui, &views, least);
                        widths[0] + widths[1] + views + separated_gaps(ui, 2)
                    };
                    let available = ui.available_width();
                    if line(widths, least) > available && line(texts, 0.0) <= available {
                        (widths, least) = (texts, 0.0);
                    }
                    ui.add_sized(
                        [widths[0], height],
                        Label::new(RichText::new(payouts).underline()),
                    )
                    .on_hover_text(STATUS_SUBMENU_PAYOUT);
                    next_separated_block(ui, widths[1]);
                    ui.add_sized(
                        [widths[1], height],
                        Label::new(RichText::new(xmr).underline()),
                    )
                    .on_hover_text(STATUS_SUBMENU_XMR);
                    // });
                    next_separated_block(ui, values_width(ui, &views, least));
                    let shown = &mut self.payout_view;
                    value_lines(ui, shown, &views, PayoutView::msg_help, least);
                });
                // ui.separator();
                // Actual logs
                egui::Frame::new().fill(DARK_GRAY).show(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .stick_to_bottom(self.payout_view == PayoutView::Oldest)
                        .max_width(ui.available_width())
                        .max_height(ui.available_height() / 2.8)
                        .auto_shrink([false; 2])
                        .show_viewport(ui, |ui, _| {
                            ui.style_mut().override_text_style = Some(egui::TextStyle::Body);
                            ui.style_mut().spacing.text_edit_width = ui.available_width();
                            match self.payout_view {
                                PayoutView::Latest => {
                                    ui.text_edit_multiline(&mut api.log_rev.as_str())
                                }
                                PayoutView::Oldest => ui.text_edit_multiline(&mut api.log.as_str()),
                                PayoutView::Biggest => {
                                    ui.text_edit_multiline(&mut api.payout_high.as_str())
                                }
                                PayoutView::Smallest => {
                                    ui.text_edit_multiline(&mut api.payout_low.as_str())
                                }
                            };
                        });
                });
            });
            // Payouts sync
            ui.group(|ui| {
                ui.horizontal(|ui| {
                    ui.add_sized([0.0, height], Label::new("Observers"));
                    if ui
                        .add_enabled(observers.len() < P2poolChain::COUNT, Button::new("+"))
                        .on_hover_text(STATUS_SUBMENU_ADD_OBSERVER)
                        .clicked()
                    {
                        observers.push(Observer::default());
                    }
                });
                let used: Vec<P2poolChain> =
                    observers.iter().filter_map(|o| o.chain.clone()).collect();
                let mut removed = None;
                for (index, observer) in observers.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        // The chain menu gets the height of the other buttons of the row.
                        ui.spacing_mut().icon_width = size_text;
                        let selected = observer
                            .chain
                            .as_ref()
                            .map_or("Chain".to_string(), ToString::to_string);
                        egui::ComboBox::from_id_salt(("observer", index))
                            .selected_text(selected)
                            .show_ui(ui, |ui| {
                                for chain in P2poolChain::iter() {
                                    if observer.chain.as_ref() == Some(&chain)
                                        || !used.contains(&chain)
                                    {
                                        let text = chain.to_string();
                                        ui.selectable_value(&mut observer.chain, Some(chain), text);
                                    }
                                }
                            })
                            .response
                            .on_hover_text(STATUS_SUBMENU_OBSERVER_CHAIN);
                        let hint = observer
                            .chain
                            .as_ref()
                            .map_or("", P2poolChain::public_observer);
                        ui.add_enabled(
                            observer.chain.is_some(),
                            TextEdit::singleline(&mut observer.url)
                                .hint_text(hint)
                                .desired_width(ui.available_width() / 3.0),
                        )
                        .on_hover_text(STATUS_SUBMENU_OBSERVER);
                        if ui
                            .button("-")
                            .on_hover_text(STATUS_SUBMENU_REMOVE_OBSERVER)
                            .clicked()
                        {
                            removed = Some(index);
                        }
                    });
                }
                if let Some(index) = removed {
                    observers.remove(index);
                }
                // The payout sync uses a copy of the observers.
                if api.observers != *observers {
                    api.observers.clone_from(observers);
                }
                ui.horizontal_wrapped(|ui| {
                    ui.add_sized([0.0, height], Label::new("Private view key"));
                    // The key stays shown until Gupax restarts.
                    let shown_id = ui.id().with("view_key_shown");
                    let shown = ui.data(|data| data.get_temp(shown_id)).unwrap_or(false);
                    let key = ui
                        .add(
                            TextEdit::singleline(&mut api.view_key)
                                .password(!shown)
                                .desired_width(ui.available_size_before_wrap().x / 3.0),
                        )
                        .on_hover_text(STATUS_SUBMENU_VIEW_KEY);
                    if ui
                        .add(Button::new("👁 Show").selected(shown))
                        .on_hover_text(STATUS_SUBMENU_SHOW_VIEW_KEY)
                        .clicked()
                    {
                        ui.data_mut(|data| data.insert_temp(shown_id, !shown));
                    }
                    if ui
                        .button("🗊 Paste")
                        .on_hover_text(STATUS_SUBMENU_PASTE_VIEW_KEY)
                        .clicked()
                    {
                        // The clipboard content arrives as a paste event in the next frame
                        // and replaces the selected key.
                        let mut state = TextEdit::load_state(ui.ctx(), key.id).unwrap_or_default();
                        let end = CCursor::new(api.view_key.chars().count());
                        state
                            .cursor
                            .set_char_range(Some(CCursorRange::two(CCursor::new(0), end)));
                        state.store(ui.ctx(), key.id);
                        key.request_focus();
                        ui.ctx().send_viewport_cmd(ViewportCommand::RequestPaste);
                    }
                    let window_busy = file_window.lock().unwrap().thread;
                    if ui
                        .add_enabled(!window_busy, Button::new("🗁 File"))
                        .on_hover_text(STATUS_SUBMENU_FILE_VIEW_KEY)
                        .clicked()
                    {
                        Gupax::spawn_file_window_thread(file_window, FileType::ViewKey);
                    }
                });
                let mut file_window = file_window.lock().unwrap();
                // An error stays until the next file is picked.
                match &file_window.view_key {
                    Some(Ok(key)) => {
                        api.view_key.clone_from(key);
                        file_window.view_key = None;
                    }
                    Some(Err(e)) => {
                        ui.label(wrapped(ui, e.as_str()));
                    }
                    None => (),
                }
                drop(file_window);
                ui.horizontal(|ui| {
                    ui.add_sized([0.0, height], Label::new("Scan from"));
                    ui.add(
                        TextEdit::singleline(&mut api.scan_from)
                            .hint_text("YYYY-MM-DD")
                            .desired_width(size_text * 7.0),
                    )
                    .on_hover_text(STATUS_SUBMENU_SCAN_FROM);
                    let today = Timestamp::now().to_zoned(TimeZone::UTC).date();
                    let mut date = scan_from_date(&api.scan_from, today);
                    // The button text is the calendar icon alone, the text field shows the date.
                    // A low window has no room for the days of the month. The user picks the day in
                    // a list.
                    let days = ui.ctx().content_rect().height() > 400.0;
                    let calendar = DatePickerButton::new(&mut date)
                        .show_icon(false)
                        .calendar(days)
                        .format("📅");
                    if ui
                        .add(calendar)
                        .on_hover_text(STATUS_SUBMENU_PICK_SCAN_FROM)
                        .changed()
                    {
                        api.scan_from = date.to_string();
                    }
                });
                ui.horizontal(|ui| {
                    let enabled = !api.syncing && p2pool_alive;
                    let disabled_reason = if api.syncing {
                        STATUS_SUBMENU_REFRESH_SYNCING
                    } else {
                        STATUS_SUBMENU_REFRESH_NO_P2POOL
                    };
                    if ui
                        .add_enabled(enabled, Button::new("Refresh"))
                        .on_hover_text(STATUS_SUBMENU_REFRESH)
                        .on_disabled_hover_text_in_view(disabled_reason)
                        .clicked()
                    {
                        payout_sync::start(&mut api, gupax_p2pool_api);
                    }
                    if api.syncing {
                        ui.spinner();
                        if ui
                            .add_enabled(!api.stop_sync, Button::new("Stop"))
                            .clicked()
                        {
                            api.stop_sync = true;
                        }
                    }
                    ui.label(wrapped(ui, api.sync.as_str()));
                });
            });
            // });
            drop(api);
            // Payout/Share Calculator
            // let button = (width / 20.0) - (SPACE * 1.666);
            ui.group(|ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    // ui.set_min_width(width - SPACE);
                    let width = ui.available_width() / 10.0;
                    if ui
                        .add_sized(
                            [width, height],
                            Button::selectable(!self.manual_hash, "Automatic"),
                        )
                        .on_hover_text(STATUS_SUBMENU_AUTOMATIC)
                        .clicked()
                    {
                        self.manual_hash = false;
                    }
                    next_separated_block(ui, width);
                    if ui
                        .add_sized(
                            [width, height],
                            Button::selectable(self.manual_hash, "Manual"),
                        )
                        .on_hover_text(STATUS_SUBMENU_MANUAL)
                        .clicked()
                    {
                        self.manual_hash = true;
                    }
                    let metrics = [
                        (Hash::Hash, "Hash", STATUS_SUBMENU_HASH),
                        (Hash::Kilo, "Kilo", STATUS_SUBMENU_KILO),
                        (Hash::Mega, "Mega", STATUS_SUBMENU_MEGA),
                        (Hash::Giga, "Giga", STATUS_SUBMENU_GIGA),
                    ];
                    for (metric, text, help) in metrics {
                        next_separated_block(ui, width_button(ui, text, &TextStyle::Body));
                        let button = Button::selectable(self.hash_metric == metric, text);
                        let button = ui.add_enabled(self.manual_hash, button);
                        if button.on_hover_text(help).clicked() {
                            self.hash_metric = metric;
                        }
                    }
                    // The slider fills the line beside its number. It goes to the next line when
                    // the room left for it is smaller than the number.
                    let number = width_beside_slider(ui, "999.999 KH/s", "");
                    next_separated_block(ui, number * 2.0);
                    ui.add_enabled_ui(self.manual_hash, |ui| {
                        let room = ui.available_size_before_wrap().x - number;
                        ui.spacing_mut().slider_width = room.max(0.0);
                        ui.add_sized(
                            [0.0, height],
                            Slider::new(&mut self.hashrate, 1.0..=1_000.0)
                                .suffix(format!(" {}", self.hash_metric)),
                        );
                    });
                })
            });
            // Actual stats
            ui.add_space(height / 2.0);
            ui.add_enabled_ui(p2pool_alive, |ui| {
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                let min_height = ui.available_height() / 1.5;
                let blocks = self.p2pool_statistics(&p2pool_api.lock().unwrap());
                let title = width_txt(ui, MANUAL_HASHRATE, &TextStyle::Body);
                let block_width = title + group_margin(ui);
                let gaps = ui.spacing().item_spacing.x * 2.0;
                let column_width = (ui.available_width() - gaps) / 3.0;
                let side_by_side = column_width >= block_width;
                let block = |ui: &mut egui::Ui, lines: &[Statistic; 4]| {
                    ui.group(|ui| {
                        ui.vertical_centered(|ui| {
                            ui.add_space(height * 2.0);
                            if side_by_side {
                                ui.set_min_height(min_height);
                            }
                            for (title, hover, value) in lines {
                                let title = ui.label(RichText::new(*title).underline());
                                if let Some(hover) = hover {
                                    title.on_hover_text(*hover);
                                }
                                ui.label(value);
                            }
                        });
                    });
                };
                if side_by_side {
                    ui.columns(blocks.len(), |columns| {
                        let columns = columns.iter_mut().zip(&blocks);
                        columns.for_each(|(ui, lines)| block(ui, lines));
                    });
                } else {
                    blocks.iter().for_each(|lines| block(ui, lines));
                }
            });
        });
    }

    fn p2pool_statistics(&self, api: &PubP2poolApi) -> [[Statistic; 4]; 3] {
        let manual = self.manual_hash;
        let hashrate = Hash::convert_to_hash(self.hashrate, self.hash_metric) as u64;
        let hashrate_line = if manual {
            let hashrate = format!("{} H/s", Unsigned::from(hashrate));
            (MANUAL_HASHRATE, None, hashrate)
        } else {
            let hashrate = format!("{} H/s", api.hashrate_1h);
            let hover = Some(STATUS_SUBMENU_YOUR_P2POOL_HASHRATE);
            ("Your P2Pool Hashrate", hover, hashrate)
        };
        let mean = |difficulty, measured: &HumanTime| {
            if manual {
                PubP2poolApi::calculate_share_or_block_time(hashrate, difficulty).display(false)
            } else {
                measured.display(false)
            }
        };
        let dominance = |total, measured: &HumanNumber| {
            if manual {
                PubP2poolApi::calculate_dominance(hashrate, total).to_string()
            } else {
                measured.to_string()
            }
        };
        [
            [
                (
                    "Monero Difficulty",
                    Some(STATUS_SUBMENU_MONERO_DIFFICULTY),
                    api.monero_difficulty.to_string(),
                ),
                (
                    "Monero Hashrate",
                    Some(STATUS_SUBMENU_MONERO_HASHRATE),
                    api.monero_hashrate.to_string(),
                ),
                (
                    "P2Pool Difficulty",
                    Some(STATUS_SUBMENU_P2POOL_DIFFICULTY),
                    api.p2pool_difficulty.to_string(),
                ),
                (
                    "P2Pool Hashrate",
                    Some(STATUS_SUBMENU_P2POOL_HASHRATE),
                    api.p2pool_hashrate.to_string(),
                ),
            ],
            [
                hashrate_line,
                (
                    "P2Pool Block Mean",
                    Some(STATUS_SUBMENU_P2POOL_BLOCK_MEAN),
                    api.p2pool_block_mean.display(false),
                ),
                (
                    "Your P2Pool Share Mean",
                    Some(STATUS_SUBMENU_P2POOL_SHARE_MEAN),
                    mean(api.p2pool_difficulty_u64, &api.p2pool_share_mean),
                ),
                (
                    "Your Solo Block Mean",
                    Some(STATUS_SUBMENU_SOLO_BLOCK_MEAN),
                    mean(api.monero_difficulty_u64, &api.solo_block_mean),
                ),
            ],
            [
                (
                    "P2Pool Miners",
                    Some(STATUS_SUBMENU_P2POOL_MINERS),
                    api.miners.to_string(),
                ),
                (
                    "P2Pool Dominance",
                    Some(STATUS_SUBMENU_P2POOL_DOMINANCE),
                    api.p2pool_percent.to_string(),
                ),
                (
                    "Your P2Pool Dominance",
                    Some(STATUS_SUBMENU_YOUR_P2POOL_DOMINANCE),
                    dominance(api.p2pool_hashrate_u64, &api.user_p2pool_percent),
                ),
                (
                    "Your Monero Dominance",
                    Some(STATUS_SUBMENU_YOUR_MONERO_DOMINANCE),
                    dominance(api.monero_hashrate_u64, &api.user_monero_percent),
                ),
            ],
        ]
    }
}

// The longest title of the P2Pool statistics, in both of their modes.
const MANUAL_HASHRATE: &str = "Manually Inputted Hashrate";

// Title, hover text and value of a line of the P2Pool statistics.
type Statistic = (&'static str, Option<&'static str>, String);

// Date of the scan date [text] that the date picker opens on, [today] if [text] holds none.
fn scan_from_date(text: &str, today: Date) -> Date {
    text.trim().parse().unwrap_or(today)
}

#[cfg(test)]
mod tests {
    use super::*;

    // An API whose numbers all differ.
    fn api() -> PubP2poolApi {
        PubP2poolApi {
            monero_difficulty: HumanNumber::from_u64(1),
            monero_hashrate: HumanNumber::from_u64(2),
            p2pool_difficulty: HumanNumber::from_u64(3),
            p2pool_hashrate: HumanNumber::from_u64(4),
            hashrate_1h: 5,
            p2pool_block_mean: HumanTime::from_u64(6),
            p2pool_share_mean: HumanTime::from_u64(7),
            solo_block_mean: HumanTime::from_u64(8),
            miners: HumanNumber::from_u64(9),
            p2pool_percent: HumanNumber::from_u64(10),
            user_p2pool_percent: HumanNumber::from_u64(11),
            user_monero_percent: HumanNumber::from_u64(12),
            p2pool_difficulty_u64: 2_000,
            monero_difficulty_u64: 3_000,
            p2pool_hashrate_u64: 400,
            monero_hashrate_u64: 500,
            ..Default::default()
        }
    }

    // The titles and values of the P2Pool statistics.
    fn statistics(status: &Status) -> Vec<String> {
        let lines = status.p2pool_statistics(&api()).into_iter().flatten();
        lines
            .map(|line| format!("{}: {}", line.0, line.2))
            .collect()
    }

    #[test]
    fn statistics_show_the_values_of_p2pool() {
        let shown = statistics(&Status::default());
        let expected = [
            "Monero Difficulty: 1",
            "Monero Hashrate: 2",
            "P2Pool Difficulty: 3",
            "P2Pool Hashrate: 4",
            "Your P2Pool Hashrate: 5 H/s",
            "P2Pool Block Mean: 6 seconds",
            "Your P2Pool Share Mean: 7 seconds",
            "Your Solo Block Mean: 8 seconds",
            "P2Pool Miners: 9",
            "P2Pool Dominance: 10",
            "Your P2Pool Dominance: 11",
            "Your Monero Dominance: 12",
        ];
        assert_eq!(shown, expected);
    }

    #[test]
    fn statistics_of_a_manual_hashrate_count_with_that_hashrate() {
        let status = Status {
            manual_hash: true,
            hashrate: 100.0,
            hash_metric: Hash::Hash,
            ..Default::default()
        };
        let shown = statistics(&status);
        let expected = [
            "Manually Inputted Hashrate: 100 H/s",
            "Your P2Pool Share Mean: 20 seconds",
            "Your Solo Block Mean: 30 seconds",
            "Your P2Pool Dominance: 25.000000%",
            "Your Monero Dominance: 20.000000%",
        ];
        let calculated = [4, 6, 7, 10, 11].map(|nr| shown[nr].as_str());
        assert_eq!(calculated, expected);
    }

    #[test]
    fn date_picker_opens_on_the_scan_date() {
        let today = Date::constant(2026, 10, 22);
        let date = Date::constant(2026, 4, 17);
        assert_eq!(scan_from_date(" 2026-04-17 ", today), date);
        assert_eq!(scan_from_date("", today), today);
        assert_eq!(scan_from_date("17/04/2026", today), today);
        // The picker writes the date as the scan reads it.
        assert_eq!(date.to_string(), "2026-04-17");
    }
}
