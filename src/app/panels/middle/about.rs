use crate::miscs::width_txt;
use egui::RichText;
use egui::{Image, Label, TextStyle, Ui, Vec2};
use log::debug;

use crate::{
    BYTES_ICON, COMMIT, GUPAX_VERSION, KEYBOARD_SHORTCUTS, OS_NAME, SPACE,
    app::keys::KeyPressed,
    components::update::Update,
    errors::{ErrorButtons, ErrorFerris},
};

impl crate::app::App {
    #[allow(clippy::too_many_arguments)]
    pub fn about_show(&mut self, key: KeyPressed, ui: &mut Ui) {
        let size = ui.available_size();
        ui.vertical(|ui|{
         debug!("App | Entering [About] Tab");
        // If [D], show some debug info with [ErrorState]
        if key.is_d() {
            debug!("App | Entering [Debug Info]");
            #[cfg(feature = "distro")]
            let distro = true;
            #[cfg(not(feature = "distro"))]
            let distro = false;
            let node_gui_len = self.node_api.lock().unwrap().output.len();
            let p2pool_gui_len = self.p2pool_api.lock().unwrap().output.len();
            let xmrig_gui_len = self.xmrig_api.lock().unwrap().output.len();
            let xmrig_proxy_gui_len = self.xmrig_proxy_api.lock().unwrap().output.len();
            let gupax_p2pool_api = self.gupax_p2pool_api.lock().unwrap();
            let debug_info = format!(
"Gupax version: {}\n
Bundled Node version: {}\n
Bundled P2Pool version: {}\n
Bundled XMRig version: {}\n
Bundled XMRig-Proxy version: {}\n
Gupax uptime: {} seconds\n
Selected resolution: {}x{}\n
Internal resolution: {}x{}\n
Operating system: {}\n
Max detected threads: {}\n
Gupax PID: {}\n
State diff: {}\n
Node list length: {}\n
Pool list length: {}\n
Admin privilege: {}\n
Release build: {}\n
Debug build: {}\n
Distro build: {}\n
Build commit: {}\n
OS Data PATH: {}\n
Gupax PATH: {}\n
P2Pool PATH: {}\n
XMRig PATH: {}\n
XMRig-Proxy PATH: {}\n
Node console byte length: {}\n
P2Pool console byte length: {}\n
XMRig console byte length: {}\n
XMRig-Proxy console byte length: {}\n
------------------------------------------ P2POOL IMAGE ------------------------------------------
{:#?}\n
------------------------------------------ XMRIG IMAGE ------------------------------------------
{:#?}\n
------------------------------------------ GUPAX-P2POOL API ------------------------------------------
payout: {:#?}
payout_u64: {:#?}
xmr: {:#?}
path_log: {:#?}\n
------------------------------------------ WORKING STATE ------------------------------------------
{:#?}\n
------------------------------------------ ORIGINAL STATE ------------------------------------------
{:#?}",
							GUPAX_VERSION,
							Update::get_version_binary(&self.state.gupax.absolute_node_path).unwrap_or(String::from("No Node binary found")),
							Update::get_version_binary(&self.state.gupax.absolute_p2pool_path).unwrap_or(String::from("No P2Pool binary found")),
							Update::get_version_binary(&self.state.gupax.absolute_xmrig_path).unwrap_or(String::from("No XMRig binary found")),
							Update::get_version_binary(&self.state.gupax.absolute_xp_path).unwrap_or(String::from("No Xmrig-Proxy binary found")),
							self.now.elapsed().as_secs_f32(),
							self.state.gupax.selected_width,
							self.state.gupax.selected_height,
							size.x,
							size.y,
							OS_NAME,
							self.max_threads,
							self.pid,
							self.diff,
							self.node_vec.len(),
							self.pool_vec.len(),
							self.admin,
							!cfg!(debug_assertions),
							cfg!(debug_assertions),
							distro,
							COMMIT,
							self.os_data_path.display(),
							self.exe,
							self.state.gupax.absolute_p2pool_path.display(),
							self.state.gupax.absolute_xmrig_path.display(),
							self.state.gupax.absolute_xp_path.display(),
							node_gui_len,
							p2pool_gui_len,
							xmrig_gui_len,
							xmrig_proxy_gui_len,
							self.p2pool_img.lock().unwrap(),
							self.xmrig_img.lock().unwrap(),
							gupax_p2pool_api.payout,
							gupax_p2pool_api.payout_u64,
							gupax_p2pool_api.xmr,
							gupax_p2pool_api.path_log,
							self.state,
							self.og.lock().unwrap(),
						);
            self.error_state
                .set(debug_info, ErrorFerris::Cute, ErrorButtons::Debug);
        }
        ui.add_space(10.0);
        ui.vertical_centered(|ui| {
            let space = SPACE * 2.0;
            ui.style_mut().override_text_style = Some(TextStyle::Heading);
            // ui.set_max_height(max_height);
            // let link_width = width / 14.0;
            title(ui);
            ui.label("is a GUI for mining");
            ui.add_space(space);
            ui.hyperlink_to("[Monero]", "https://www.getmonero.org");
            ui.label("on");
            ui.hyperlink_to("[P2Pool]", "https://www.github.com/SChernykh/p2pool");
            ui.add_space(space);
            ui.label("using");
            ui.add_space(space);
            ui.hyperlink_to("[Monerod]", "https://github.com/monero-project/monero");
            ui.hyperlink_to("[Xmrig]", "https://www.github.com/xmrig/xmrig");
            ui.hyperlink_to("[Xmrig-Proxy]", "https://www.github.com/xmrig/xmrig-proxy");
            ui.add_space(space);
            ui.label(" and participating in");
            ui.hyperlink_to("[XvB Bonus Hashrate Raffle]", "https://xmrvsbeast.com");
            ui.add_space(space);
            // A narrow window gets a smaller text, so that its lines stay whole.
            let border = KEYBOARD_SHORTCUTS.lines().next().unwrap_or_default();
            let style = if width_txt(ui, border, &TextStyle::Heading) > ui.available_width() {
                TextStyle::Body
            } else {
                TextStyle::Heading
            };
            let shortcuts = Label::new(RichText::new(KEYBOARD_SHORTCUTS).text_style(style));
            ui.add_sized([ui.available_width(), 0.0], shortcuts);
            ui.add_space(space);

            if cfg!(debug_assertions) {
                ui.label(format!(
                    "Gupax is running in debug mode - {}",
                    self.now.elapsed().as_secs_f64()
                ));
            }
            ui.label(format!(
                "Gupax has been running for\n{}",
                self.pub_sys.lock().unwrap().gupax_uptime
            ));
        });
        });
    }
}

fn title(ui: &mut Ui) {
    let width = ui.text_style_height(&TextStyle::Heading) * 20.0;
    ui.add_sized(
        Vec2::new(width.min(ui.available_width()), 226.0),
        Image::from_bytes("bytes://icon.png", BYTES_ICON),
    );
    ui.label("Gupax");
}

#[cfg(test)]
mod tests {
    use crate::OS_NAME;
    use crate::app::App;
    use crate::app::eframe_impl::ProcessStatesGui;
    use crate::app::keys::KeyPressed;
    use egui::accesskit::Role;
    use egui::{Context, RawInput, Rect, pos2};
    use std::time::Instant;

    // The debug info the D key shows on the About tab, in a window of 800x600.
    fn debug_info() -> String {
        let mut app = App::in_memory(Instant::now(), sysinfo::System::new(), vec![]);
        let input = RawInput {
            screen_rect: Some(Rect::from_min_max(pos2(0.0, 0.0), pos2(800.0, 600.0))),
            ..Default::default()
        };
        let output = Context::default().run_ui(input, |ui| {
            let states = ProcessStatesGui::new(&app);
            app.middle_panel(ui, KeyPressed::D, &states);
        });
        output.drop_without_applying_deltas();
        app.error_state.msg
    }

    #[test]
    fn debug_info_gives_the_node_version_under_its_label() {
        let version = "Bundled Node version: No Node binary found\n";
        assert!(debug_info().contains(version), "{}", debug_info());
    }

    #[test]
    fn debug_info_gives_the_size_of_the_page_under_its_label() {
        let size = "Internal resolution: 784x584\n";
        assert!(debug_info().contains(size), "{}", debug_info());
    }

    #[test]
    fn debug_info_gives_the_system_under_its_label() {
        let system = format!("Operating system: {OS_NAME}\n");
        assert!(debug_info().contains(&system), "{}", debug_info());
    }

    #[test]
    fn debug_info_gives_the_length_of_the_node_console_under_its_label() {
        let length = "Node console byte length: 0\n";
        assert!(debug_info().contains(length), "{}", debug_info());
    }

    #[test]
    fn the_name_follows_the_logo() {
        let ctx = Context::default();
        ctx.enable_accesskit();
        let mut output = ctx.run_ui(RawInput::default(), super::title);
        let update = output.platform_output.accesskit_update.take().unwrap();
        output.drop_without_applying_deltas();
        let bounds = |found: &dyn Fn(&egui::accesskit::Node) -> bool| {
            update
                .nodes
                .iter()
                .find(|(_, node)| found(node))
                .and_then(|(_, node)| node.bounds())
        };
        let logo = bounds(&|node| node.role() == Role::Image).unwrap();
        let name = bounds(&|node| node.role() == Role::Label && node.value() == Some("Gupax"))
            .expect("the name is shown");
        assert!(logo.y1 <= name.y0);
    }
}
