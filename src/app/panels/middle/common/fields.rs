use egui::{Color32, Response, RichText, TextEdit, Ui};

use crate::app::panels::sections::{cell, field_help, row, row_end, text_edit, wide_row};
use crate::helper::payout_sync::subaddress_ok;
use crate::regex::{REGEXES, Regexes};
use crate::utils::constants::*;

/// A text setting. A text is valid when it is filled and passes every one of `checks`.
#[derive(Clone, Copy)]
pub struct Field {
    /// Most characters it takes.
    pub max: u8,
    pub help: &'static str,
    pub hint: &'static str,
    pub checks: &'static [fn(&str) -> bool],
}

const fn port(help: &'static str) -> Field {
    Field::new(5, help, &[|port| REGEXES.port.is_match(port)])
}

pub const MONERO_ADDRESS: Field = Field {
    hint: "4...",
    ..Field::new(95, P2POOL_ADDRESS, &[Regexes::addr_ok])
};
pub const MONERO_SUBADDRESS: Field = Field {
    hint: "8...",
    ..Field::new(95, P2POOL_SUBADDRESS, &[subaddress_ok])
};
pub const POOL_NAME: Field = Field::new(30, XMRIG_NAME, &[|name| name.trim() == name]);
pub const POOL_IP: Field = Field::new(255, XMRIG_IP, &[Regexes::host_ok]);
pub const POOL_PORT: Field = port(XMRIG_PORT);
pub const RIG_ID: Field = Field::new(30, XMRIG_RIG, &[]);
pub const API_IP: Field = Field::new(255, XMRIG_API_IP, &[Regexes::api_ip_ok]);
pub const API_PORT: Field = port(XMRIG_API_PORT);
pub const API_TOKEN: Field = Field::new(255, XMRIG_API_TOKEN, &[]);
/// Taken by the proxy and by the stratum server of P2Pool.
pub const BIND_PORT: Field = port(HELP_STRATUM_PORT);
pub const BIND_IP: Field = Field::new(255, HELP_STRATUM_IP, &[Regexes::proxy_bind_ip_ok]);
pub const NODE_NAME: Field = Field::new(30, P2POOL_NAME, &[|name| name.trim() == name]);
pub const NODE_IP: Field = Field::new(255, P2POOL_NODE_IP, &[Regexes::host_ok]);
pub const NODE_RPC: Field = port(P2POOL_RPC_PORT);
pub const NODE_ZMQ: Field = port(P2POOL_ZMQ_PORT);
pub const RPC_IP: Field = Field::new(255, NODE_API_BIND, &[Regexes::rpc_bind_ip_ok]);
pub const RPC_PORT: Field = port(NODE_API_PORT);
pub const ZMQ_IP: Field = Field::new(255, NODE_ZMQ_BIND, &[Regexes::bind_ip_ok]);
pub const ZMQ_PORT: Field = port(NODE_ZMQ_PORT);

impl Field {
    const fn new(max: u8, help: &'static str, checks: &'static [fn(&str) -> bool]) -> Self {
        let hint = "";
        Self {
            max,
            help,
            hint,
            checks,
        }
    }

    pub fn is_valid(&self, text: &str) -> bool {
        !text.is_empty() && self.checks.iter().all(|check| check(text))
    }

    // The count of characters, then whether the text is empty, valid or wrong.
    fn state(&self, text: &str) -> (String, Color32) {
        let (mark, color) = match text {
            "" => ("➖", Color32::LIGHT_GRAY),
            text if self.is_valid(text) => ("✔", Color32::from_rgb(100, 230, 100)),
            _ => ("❌", Color32::from_rgb(230, 50, 50)),
        };
        (
            format!("{}/{} {mark}", text.chars().count(), self.max),
            color,
        )
    }

    fn show(&self, ui: &mut Ui, text: &mut String) -> Response {
        let edit = TextEdit::singleline(text)
            .char_limit(self.max.into())
            .hint_text(self.hint);
        let field = text_edit(ui, edit);
        let field = field_help(ui, field, text, self.help);
        let (state, color) = self.state(text);
        let width = row_end(ui) - ui.spacing().item_spacing.x;
        cell(ui, width, RichText::new(state).color(color));
        field
    }
}

pub fn text_row(ui: &mut Ui, label: &str, field: Field, text: &mut String) -> Response {
    row(ui, label, |ui| field.show(ui, text))
}

/// A [`text_row`] whose field can take the width of the page.
pub fn wide_text_row(ui: &mut Ui, label: &str, field: Field, text: &mut String) -> Response {
    wide_row(ui, label, |ui| field.show(ui, text))
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Context, Event, Key, Modifiers, RawInput};

    // [at] places the cursor before the text is typed.
    fn type_in(field: Field, content: &mut String, at: Key, text: &str) {
        let ctx = Context::default();
        let key = |key| Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        for events in [
            vec![],
            vec![key(Key::Tab)],
            vec![key(at)],
            vec![Event::Text(text.to_string())],
        ] {
            let input = RawInput {
                events,
                ..Default::default()
            };
            ctx.run_ui(input, |ui| {
                text_row(ui, "", field, content);
            })
            .drop_without_applying_deltas();
        }
    }

    #[test]
    fn field_takes_characters_up_to_its_limit() {
        let port = Field::new(5, "", &[]);
        let mut text = "3333".to_string();
        type_in(port, &mut text, Key::End, "é");
        assert_eq!(text, "3333é");
        type_in(port, &mut text, Key::Home, "é");
        assert_eq!(text, "3333é");
        assert_eq!(port.state(&text).0, "5/5 ✔");
    }

    #[test]
    fn address_field_takes_characters_up_to_95() {
        let mut address = "4".repeat(94);
        type_in(MONERO_ADDRESS, &mut address, Key::End, "é");
        assert_eq!(address, "4".repeat(94) + "é");
        type_in(MONERO_ADDRESS, &mut address, Key::Home, "é");
        assert_eq!(address, "4".repeat(94) + "é");
        assert_eq!(MONERO_ADDRESS.state(&address).0, "95/95 ❌");
    }

    #[test]
    fn empty_field_is_neither_valid_nor_wrong() {
        assert!(!POOL_NAME.is_valid(""));
        assert_eq!(POOL_NAME.state("").0, "0/30 ➖");
    }
}
