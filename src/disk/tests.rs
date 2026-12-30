//---------------------------------------------------------------------------------------------------- TESTS
#[cfg(test)]
mod test {
    use crate::disk::node::Node;
    use crate::disk::pool::Pool;
    use crate::disk::state::State;

    // Line of P2Pool announcing a block of the pool that paid [xmr] at [height].
    fn payout_line(date: &str, xmr: &str, height: u64) -> String {
        format!(
            "NOTICE  {date} P2Pool Your wallet 4AAA got a payout of {xmr} XMR in block {height}"
        )
    }

    #[test]
    fn state_of_the_previous_release() {
        let state = State::to_string(&State::new()).unwrap();
        let previous = state.replace("observers = []\n", "");
        assert_ne!(previous, state);
        // The version check reads the state before any merge.
        assert!(State::from_str(&previous).is_ok());
    }

    #[test]
    fn state_saved_before_the_external_bind_warning_leaves_it_unanswered() {
        let state = State::to_string(&State::new()).unwrap();
        let previous = state.replace("confirmed_external_bind = false\n", "");
        assert_ne!(previous, state);
        let loaded = State::from_str(&previous).unwrap();
        assert!(!loaded.node.confirmed_external_bind);
    }

    #[test]
    fn state_saved_before_the_subaddress_of_p2pool_has_none() {
        let state = State::to_string(&State::new()).unwrap();
        let previous = state.replace("subaddress = \"\"\n", "");
        assert_ne!(previous, state);
        let loaded = State::from_str(&previous).unwrap();
        assert!(loaded.p2pool.subaddress.is_empty());
    }

    #[test]
    fn state_that_holds_the_removed_selection_of_the_xvb_pool() {
        let state = State::to_string(&State::new()).unwrap();
        let selection = "[xvb]\nmanual_pool_enabled = true\nmanual_pool_eu = false\n";
        let previous = state.replace("[xvb]\n", selection);
        assert_ne!(previous, state);
        assert!(State::from_str(&previous).is_ok());
    }

    #[test]
    fn stratum_port_0_in_the_state_gives_the_default_port() {
        use crate::utils::constants::P2POOL_PORT_DEFAULT;

        let mut state = State::new();
        state.p2pool.stratum_port = 0;
        let saved = State::to_string(&state).unwrap();
        let loaded = State::from_str(&saved).unwrap();
        assert_eq!(loaded.p2pool.stratum_port, P2POOL_PORT_DEFAULT);
        let merged = State::merge(&saved).unwrap();
        assert_eq!(merged.p2pool.stratum_port, P2POOL_PORT_DEFAULT);
    }

    #[test]
    fn node_log_level_above_the_levels_of_monerod_in_the_state_gives_its_default_level() {
        for (saved, read) in [(6, 0), (5, 0), (4, 4), (1, 1)] {
            let mut state = State::new();
            state.node.log_level = saved;
            let saved = State::to_string(&state).unwrap();
            let loaded = State::from_str(&saved).unwrap();
            assert_eq!(loaded.node.log_level, read);
            let merged = State::merge(&saved).unwrap();
            assert_eq!(merged.node.log_level, read);
        }
    }

    #[test]
    fn serde_default_state() {
        let state = State::new();
        let string = State::to_string(&state).unwrap();
        State::from_str(&string).unwrap();
    }
    #[test]
    fn serde_default_node() {
        let node = Node::new_vec();
        let string = Node::to_string(&node).unwrap();
        Node::from_str_to_vec(&string).unwrap();
    }
    #[test]
    fn serde_default_pool() {
        let pool = Pool::new_vec();
        let string = Pool::to_string(&pool).unwrap();
        Pool::from_str_to_vec(&string).unwrap();
    }

    #[test]
    fn default_selections_are_the_first_entries_of_the_default_lists() {
        use crate::app::panels::middle::common::list_poolnode::PoolNode;
        use crate::disk::state::SelectedPoolNode;

        let first = |list: Vec<(String, PoolNode)>| SelectedPoolNode {
            index: 0,
            name: list[0].0.clone(),
            ip: list[0].1.ip().to_string(),
            rpc: list[0].1.port().to_string(),
            zmq_rig: list[0].1.custom().to_string(),
        };
        let state = State::new();
        assert_eq!(state.p2pool.selected_node, first(Node::new_vec()));
        assert_eq!(state.xmrig.selected_pool, first(Pool::new_vec()));
        assert_eq!(state.xmrig_proxy.selected_pool, first(Pool::new_vec()));
    }

    #[test]
    fn serde_custom_node() {
        let node = r#"
			['Local Monero Node']
			ip = "localhost"
			rpc = "18081"
			zmq = "18083"

			['asdf-_. ._123']
			ip = "localhost"
			rpc = "11"
			zmq = "1234"

			['aaa     bbb']
			ip = "192.168.2.333"
			rpc = "1"
			zmq = "65535"
		"#;
        let node = Node::from_str_to_vec(node).unwrap();
        Node::to_string(&node).unwrap();
    }

    #[test]
    fn serde_custom_pool() {
        let pool = r#"
			['Local P2Pool']
			rig = "Gupax_v1.0.0"
			ip = "localhost"
			port = "3333"

			['aaa xx .. -']
			rig = "Gupax"
			ip = "192.168.22.22"
			port = "1"

			['           a']
			rig = "Gupax_v1.0.0"
			ip = "127.0.0.1"
			port = "65535"
		"#;
        let pool = Pool::from_str_to_vec(pool).unwrap();
        Pool::to_string(&pool).unwrap();
    }

    #[test]
    fn state_saved_before_the_ban_list_setting_loads_with_the_ban_list_on() {
        let saved = toml::to_string(&State::new()).unwrap();
        let setting = "ban_list = true\n";
        assert_eq!(saved.matches(setting).count(), 1, "{saved}");
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.toml");
        std::fs::write(&path, saved.replace(setting, "")).unwrap();
        let state = State::get(&path).unwrap();
        assert!(state.node.ban_list);
        assert!(std::fs::read_to_string(&path).unwrap().contains(setting));
    }

    #[test]
    fn node_or_pool_with_a_quote_or_an_invisible_character_is_read_back() {
        use crate::app::panels::middle::common::list_poolnode::PoolNode;

        let nodes = vec![
            ("Bob's node".to_string(), Node::localhost()),
            ("\"Alice\" \\ node".to_string(), Node::localhost()),
        ];
        let saved = Node::to_string(&nodes).unwrap();
        assert_eq!(Node::from_str_to_vec(&saved).unwrap(), nodes);
        let pool = PoolNode::Pool(Pool {
            rig: "rig\u{200b}".to_string(),
            ip: "localhost".to_string(),
            port: "3333".to_string(),
        });
        let pools = vec![
            ("Bob's pool".to_string(), pool),
            ("Local P2Pool".to_string(), Pool::p2pool()),
        ];
        let saved = Pool::to_string(&pools).unwrap();
        assert_eq!(Pool::from_str_to_vec(&saved).unwrap(), pools);
    }

    // Make sure we keep the user's old values that are still
    // valid but discard the ones that don't exist anymore.
    #[test]
    fn merge_state() {
        let bad_state = r#"
			[gupax]
			SETTING_THAT_DOESNT_EXIST_ANYMORE = 123123
			simple = false
			auto_update = true
			auto_p2pool = false
			auto_xmrig = false
			ask_before_quit = true
			save_before_quit = true
			p2pool_path = "p2pool/p2pool"
			xmrig_path = "xmrig/xmrig"
			absolute_p2pool_path = ""
			absolute_xmrig_path = ""
			selected_width = 0
			selected_height = 0
			tab = "About"
			ratio = "Width"

			[p2pool]
			SETTING_THAT_DOESNT_EXIST_ANYMORE = "String"
			simple = true
			mini = true
			auto_ping = true
			auto_select = true
			out_peers = 10
			in_peers = 450
			log_level = 6
			arguments = ""
			address = "44hintoFpuo3ugKfcqJvh5BmrsTRpnTasJmetKC4VXCt6QDtbHVuixdTtsm6Ptp7Y8haXnJ6j8Gj2dra8CKy5ewz7Vi9CYW"
			name = "Local Monero Node"
			ip = "localhost"
			rpc = "18081"
			zmq = "18083"
			selected_index = 0
			selected_name = "Local Monero Node"
			selected_ip = "localhost"
			selected_rpc = "18081"
			selected_zmq = "18083"

			[xmrig]
			SETTING_THAT_DOESNT_EXIST_ANYMORE = true
			simple = true
			pause = 0
			simple_rig = ""
			arguments = ""
			tls = false
			keepalive = false
			max_threads = 32
			current_threads = 16
			address = ""
			api_ip = "localhost"
			api_port = "18088"
			name = "Local P2Pool"
			rig = "Gupax_v1.0.0"
			ip = "localhost"
			port = "3333"
			selected_index = 0
			selected_name = "Local P2Pool"
			selected_rig = "Gupax_v1.0.0"
			selected_ip = "localhost"
			selected_port = "3333"

            [xvb]
            token = ""
			[version]
			gupax = "v1.0.0"
			p2pool = "v2.5"
			xmrig = "v6.18.0"
		"#.to_string();
        let merged_state = State::merge(&bad_state).unwrap();
        let merged_state = State::to_string(&merged_state).unwrap();
        println!("{}", merged_state);
        assert!(merged_state.contains("in_peers = 450"));
        assert!(merged_state.contains("log_level = 6"));
        assert!(!merged_state.contains("SETTING_THAT_DOESNT_EXIST_ANYMORE"));
        assert!(merged_state.contains("44hintoFpuo3ugKfcqJvh5BmrsTRpnTasJmetKC4VXCt6QDtbHVuixdTtsm6Ptp7Y8haXnJ6j8Gj2dra8CKy5ewz7Vi9CYW"));
        assert!(merged_state.contains("backup_host = true"));
    }

    #[test]
    fn create_and_serde_gupax_p2pool_api() {
        use crate::disk::gupax_p2pool_api::GupaxP2poolApi;

        // Create the files.
        let dir = tempfile::tempdir().unwrap();
        let mut api = GupaxP2poolApi::temporary(dir.path());
        println!("{:#?}", api);

        // Write some fake data.
        let line = "NOTICE  2022-01-27 01:30:23.1377 P2Pool You received a payout of 0.000000000001 XMR in block 2642816";
        api.record_found_block(line).unwrap();
        println!("AFTER WRITE: {:#?}", api);

        // Read
        GupaxP2poolApi::read_all_files_and_update(&mut api).unwrap();
        println!("AFTER READ: {:#?}", api);

        // Assert that the file read mutated the internal struct correctly.
        assert_eq!(api.payout_u64, 1);
        assert_eq!(api.xmr.to_u64(), 1);
        assert!(!api.payout_ord.is_empty());
        assert!(
            api.log
                .contains("2022-01-27 01:30:23.1377 | 0.000000000001 XMR | Block 2,642,816")
        );
    }

    #[test]
    fn ports_of_custom_arguments() {
        use crate::app::submenu_enum::SubmenuP2pool;
        use crate::disk::state::{Node as NodeState, P2pool, StartOptionsMode, XmrigProxy};
        use crate::helper::node::ImgNode;

        // The ZMQ RPC port is another socket than the ZMQ publisher P2Pool uses.
        let node = NodeState {
            simple: false,
            arguments:
                "--zmq-pub tcp://127.0.0.1:18084 --rpc-bind-port 18089 --zmq-rpc-bind-port 18082"
                    .to_string(),
            ..NodeState::default()
        };
        assert_eq!(node.ports(), (18089, 18084));
        let img = ImgNode::new(&node, &StartOptionsMode::Custom);
        assert_eq!((img.rpc_port, img.zmq_port), (18089, 18084));
        let node = NodeState {
            simple: false,
            api_port: String::new(),
            zmq_port: "18084".to_string(),
            ..NodeState::default()
        };
        assert_eq!(node.ports().1, 18084);

        let p2pool = P2pool {
            submenu: SubmenuP2pool::Advanced,
            arguments: "--stratum 0.0.0.0:3334 --mini".to_string(),
            ..P2pool::default()
        };
        assert_eq!(p2pool.stratum_port(), 3334);

        let proxy = XmrigProxy {
            simple: false,
            arguments: "--bind 0.0.0.0:3356 --http-host 127.0.0.1 --http-port 18089".to_string(),
            ..XmrigProxy::default()
        };
        assert_eq!((proxy.bind_port(), proxy.api_port()), (3356, 18089));
    }

    #[test]
    fn a_short_option_reads_a_value_attached_to_its_letter() {
        use crate::disk::state::{XmrigProxy, values};

        let arguments = "--http-access-token -bsecret -o 127.0.0.1:3333 -b0.0.0.0:3356";
        let binds: Vec<_> = values(arguments, &["-b"]).collect();
        assert_eq!(binds, ["0.0.0.0:3356"]);
        let token = values(arguments, &["--http-access-token"]).next();
        assert_eq!(token, Some("-bsecret"));
        let pools: Vec<_> = values("--pass -oops -o 127.0.0.1:3333", &["-o"]).collect();
        assert_eq!(pools, ["127.0.0.1:3333"]);
        assert_eq!(values("-u -bob", &["-b"]).next(), None);
        let after_value: Vec<_> = values("--pass=x -b0.0.0.0:3356", &["-b"]).collect();
        assert_eq!(after_value, ["0.0.0.0:3356"]);
        let proxy = XmrigProxy {
            simple: false,
            arguments: arguments.to_string(),
            ..XmrigProxy::default()
        };
        assert_eq!(proxy.bind_port(), 3356);
    }

    #[test]
    fn stratum_port_of_a_p2pool_params_file() {
        use crate::app::submenu_enum::SubmenuP2pool;
        use crate::disk::state::P2pool;
        use crate::helper::p2pool::ImgP2pool;
        use crate::utils::constants::P2POOL_PORT_DEFAULT;

        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("p2pool.conf"),
            "stratum 0.0.0.0:3333\nstratum 0.0.0.0:3334\t# local\n",
        )
        .unwrap();
        let p2pool = P2pool {
            submenu: SubmenuP2pool::Advanced,
            arguments: "--params-file p2pool.conf".to_string(),
            ..P2pool::default()
        };
        let read = p2pool.with_params_file(&dir.path().join("p2pool"));
        std::fs::remove_file(dir.path().join("p2pool.conf")).unwrap();
        assert_eq!(read.stratum_port(), 3334);
        assert_eq!(read.current_port(false, &ImgP2pool::new()), 3334);
        let unread = p2pool.with_params_file(&dir.path().join("p2pool"));
        assert_eq!(unread.stratum_port(), P2POOL_PORT_DEFAULT);
    }

    #[test]
    fn params_file_of_p2pool_read_only_in_advanced_mode() {
        use crate::app::submenu_enum::SubmenuP2pool;
        use crate::disk::state::P2pool;

        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("p2pool.conf"), "stratum 0.0.0.0:3334\n").unwrap();
        let p2pool = P2pool {
            submenu: SubmenuP2pool::Simple,
            arguments: "--params-file p2pool.conf".to_string(),
            ..P2pool::default()
        };
        let read = p2pool.with_params_file(&dir.path().join("p2pool"));
        assert_eq!(read.read_arguments, None);
    }

    #[test]
    fn local_node_ports_in_p2pool_default_arguments() {
        use crate::disk::state::{P2pool, StartOptionsMode};

        let p2pool = P2pool {
            local_node: true,
            ..P2pool::default()
        };
        let backup_nodes = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let path = std::path::Path::new("");
        let args =
            p2pool.start_options(path, &backup_nodes, StartOptionsMode::Simple, 18084, 18089);
        assert!(args.contains("--host 127.0.0.1 --rpc-port 18089 --zmq-port 18084"));
    }

    #[test]
    fn stratum_port_in_p2pool_advanced_arguments() {
        use crate::disk::state::{P2pool, StartOptionsMode};

        let p2pool = P2pool {
            stratum_port: 3334,
            ..P2pool::default()
        };
        let backup_nodes = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let path = std::path::Path::new("");
        let args = p2pool.start_options(
            path,
            &backup_nodes,
            StartOptionsMode::Advanced,
            18084,
            18089,
        );
        assert!(args.contains("--stratum [::]:3334,0.0.0.0:3334"), "{args}");
    }

    #[test]
    fn node_given_to_p2pool_at_an_address_it_connects_to() {
        use crate::app::panels::middle::common::list_poolnode::PoolNode;
        use crate::components::node::RemoteNode;
        use crate::disk::state::{P2pool, StartOptionsMode};

        let path = std::path::Path::new("");
        let unspecified_v6 = if cfg!(windows) { "::1" } else { "127.0.0.1" };
        for (ip, given) in [
            ("[2001:db8::5]", "2001:db8::5"),
            ("::ffff:198.51.100.5", "198.51.100.5"),
            ("[::FFFF:c633:6405]", "198.51.100.5"),
            ("0.0.0.0", "127.0.0.1"),
            ("::", unspecified_v6),
            ("[::]", unspecified_v6),
        ] {
            let p2pool = P2pool {
                ip: ip.to_string(),
                backup_host: true,
                ..P2pool::default()
            };
            let backup = PoolNode::Node(Node {
                ip: ip.to_string(),
                rpc: "18082".to_string(),
                zmq: "18083".to_string(),
            });
            let backup_nodes = std::sync::Arc::new(std::sync::Mutex::new(vec![backup]));
            let main = format!("--host {given} --rpc-port {} ", p2pool.rpc);
            let backup = format!("--host {given} --rpc-port 18082 ");
            let mode = StartOptionsMode::Simple;
            let args = p2pool.start_options(path, &backup_nodes, mode, 18084, 18089);
            assert!(args.contains(&backup), "{args}");
            let mode = StartOptionsMode::Advanced;
            let args = p2pool.start_options(path, &backup_nodes, mode, 18084, 18089);
            assert!(args.contains(&main) && args.contains(&backup), "{args}");
        }
        let p2pool = P2pool {
            selected_remote_node: Some(RemoteNode {
                ip: "::ffff:198.51.100.7".parse().unwrap(),
                rpc: 18081,
                zmq: 18083,
                ms: 0,
            }),
            ..P2pool::default()
        };
        let backup_nodes = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let mode = StartOptionsMode::Simple;
        let args = p2pool.start_options(path, &backup_nodes, mode, 18084, 18089);
        assert!(args.contains("--host 198.51.100.7 "), "{args}");
    }

    #[test]
    fn node_written_in_two_forms_is_given_to_p2pool_once() {
        use crate::app::panels::middle::common::list_poolnode::PoolNode;
        use crate::disk::state::{P2pool, StartOptionsMode};

        let path = std::path::Path::new("");
        for (ip, backup_ips, given) in [
            ("2001:db8::5", vec!["[2001:DB8::5]"], 1),
            ("Node.Example.org", vec!["node.example.org"], 1),
            ("198.51.100.7", vec!["::ffff:198.51.100.7"], 1),
            ("localhost", vec!["LocalHost", "127.0.0.1"], 1),
            ("127.0.0.1", vec!["0.0.0.0"], 1),
            ("node.example.com", vec!["localhost", "127.0.0.1"], 2),
        ] {
            let p2pool = P2pool {
                ip: ip.to_string(),
                backup_host: true,
                ..P2pool::default()
            };
            // A port can be written with a leading zero.
            let backup = |ip: &str| {
                PoolNode::Node(Node {
                    ip: ip.to_string(),
                    rpc: format!("0{}", p2pool.rpc),
                    zmq: format!("0{}", p2pool.zmq),
                })
            };
            let backups = backup_ips.into_iter().map(backup).collect();
            let backup_nodes = std::sync::Arc::new(std::sync::Mutex::new(backups));
            let mode = StartOptionsMode::Advanced;
            let args = p2pool.start_options(path, &backup_nodes, mode, 18084, 18089);
            assert_eq!(args.matches("--host ").count(), given, "{args}");
        }
    }

    #[test]
    fn node_or_pool_file_without_an_entry_is_read_as_the_default_list() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("node.toml");
        std::fs::write(&path, "").unwrap();
        assert_eq!(Node::get(&path).unwrap(), Node::new_vec());
        let path = dir.path().join("pool.toml");
        std::fs::write(&path, "").unwrap();
        assert_eq!(Pool::get(&path).unwrap(), Pool::new_vec());
    }

    #[test]
    fn settings_or_list_file_that_cannot_be_read_is_kept() {
        use crate::disk::errors::TomlError;

        let dir = tempfile::tempdir().unwrap();
        let path = |name: &str| dir.path().join(name);
        let not_utf8 = [b'a', 0xff, b'\n'];
        let names = ["state.toml", "node.toml", "pool.toml"];
        for name in names {
            std::fs::write(path(name), not_utf8).unwrap();
        }
        let read = [
            State::get(&path("state.toml")).err(),
            Node::get(&path("node.toml")).err(),
            Pool::get(&path("pool.toml")).err(),
        ];
        for (name, read) in names.into_iter().zip(read) {
            let Some(TomlError::Io(e)) = read else {
                panic!("{name}: {read:?}");
            };
            assert_eq!(e.kind(), std::io::ErrorKind::InvalidData, "{name}");
            assert_eq!(std::fs::read(path(name)).unwrap(), not_utf8, "{name}");
        }
    }

    #[test]
    fn file_moved_aside_keeps_an_earlier_backup() {
        use crate::disk::move_aside;

        let dir = tempfile::tempdir().unwrap();
        let path = |name: &str| dir.path().join(name);
        std::fs::write(path("node.toml.bak"), "earlier").unwrap();
        std::fs::write(path("node.toml"), "later").unwrap();
        assert_eq!(
            move_aside(&path("node.toml")).unwrap(),
            path("node.toml.1.bak")
        );
        assert!(!path("node.toml").exists());
        let read = |name| std::fs::read_to_string(path(name)).unwrap();
        assert_eq!(read("node.toml.1.bak"), "later");
        assert_eq!(read("node.toml.bak"), "earlier");
    }

    #[test]
    fn missing_settings_or_list_file_is_created_with_the_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = |name: &str| dir.path().join(name);
        assert!(State::get(&path("state.toml")).is_ok());
        assert_eq!(Node::get(&path("node.toml")).unwrap(), Node::new_vec());
        assert_eq!(Pool::get(&path("pool.toml")).unwrap(), Pool::new_vec());
        for name in ["state.toml", "node.toml", "pool.toml"] {
            assert!(path(name).exists(), "{name}");
        }
    }

    #[test]
    fn remove_orphaned_payouts() {
        use crate::disk::gupax_p2pool_api::GupaxP2poolApi;

        let dir = tempfile::tempdir().unwrap();
        let mut api = GupaxP2poolApi::temporary(dir.path());
        let payout = |xmr: &str, height: u64| payout_line("2026-10-01 10:00:00.0000", xmr, height);
        api.record_found_block(&payout("0.000496318620", 3500000))
            .unwrap();
        api.record_found_block(&payout("0.000000000002", 3500001))
            .unwrap();
        assert_eq!(api.xmr.to_u64(), 496318622);
        // Another Gupax adds a payout.
        api.clone()
            .record_found_block(&payout("0.000000000003", 3500002))
            .unwrap();

        // The first block was orphaned, the other one has no payout.
        let api = std::sync::Mutex::new(api);
        let removed = |heights: &[u64], kept: &[(u64, u64)], orphaned: &[(u64, u64)]| {
            GupaxP2poolApi::remove_payouts(&api, heights, kept, orphaned).unwrap()
        };
        assert_eq!(removed(&[3500000, 3400000], &[], &[]), 1);
        assert_eq!(removed(&[3400000], &[], &[]), 0);
        // The block that replaced an orphaned one paid the user.
        assert_eq!(removed(&[3500001], &[(3500001, 2)], &[]), 0);
        // An orphaned block paid 30 at the height of another block of the pool.
        api.lock()
            .unwrap()
            .record_found_block(&payout("0.000000000030", 3500002))
            .unwrap();
        assert_eq!(removed(&[], &[], &[(3500002, 30)]), 1);

        let mut api = api.into_inner().unwrap();
        api.read_all_files_and_update().unwrap();
        assert_eq!(api.payout_u64, 2);
        assert_eq!(api.xmr.to_u64(), 5);
        assert_eq!(
            api.log,
            "2026-10-01 10:00:00.0000 | 0.000000000002 XMR | Block 3,500,001\n\
             2026-10-01 10:00:00.0000 | 0.000000000003 XMR | Block 3,500,002\n"
        );
    }

    #[test]
    fn merge_synced_payouts() {
        use crate::disk::gupax_p2pool_api::GupaxP2poolApi;
        use crate::xmr::AtomicUnit;

        let dir = tempfile::tempdir().unwrap();
        let mut api = GupaxP2poolApi::temporary(dir.path());
        // Payouts seen in the P2Pool output, the first one truncated, 1 atomic unit lower.
        api.record_found_block(&payout_line(
            "2026-09-29 10:00:00.0000",
            "0.000496318619",
            3498000,
        ))
        .unwrap();
        api.record_found_block(&payout_line(
            "2026-10-01 10:00:00.1234",
            "0.000000000002",
            3500001,
        ))
        .unwrap();

        // The synced payouts include them, an older one, and one to another address in a block.
        let payouts = [
            ("2026-09-29 10:00:00.0000", 496318620, 3498000),
            ("2026-10-01 10:00:00.0000", 2, 3500001),
            ("2026-09-30 10:00:00.0000", 5, 3499000),
            ("2026-10-01 10:00:00.0000", 30, 3500001),
        ]
        .map(|(date, amount, height)| (date.to_string(), AtomicUnit::from_u64(amount), height));
        let api = std::sync::Mutex::new(api);
        assert_eq!(GupaxP2poolApi::merge_payouts(&api, &payouts).unwrap(), 2);
        assert_eq!(GupaxP2poolApi::merge_payouts(&api, &payouts).unwrap(), 0);

        let mut api = api.into_inner().unwrap();
        api.read_all_files_and_update().unwrap();
        assert_eq!(api.payout_u64, 4);
        assert_eq!(api.xmr.to_u64(), 496318656);
        assert_eq!(
            api.log,
            "2026-09-29 10:00:00.0000 | 0.000496318619 XMR | Block 3,498,000\n\
             2026-09-30 10:00:00.0000 | 0.000000000005 XMR | Block 3,499,000\n\
             2026-10-01 10:00:00.0000 | 0.000000000030 XMR | Block 3,500,001\n\
             2026-10-01 10:00:00.1234 | 0.000000000002 XMR | Block 3,500,001\n"
        );
    }

    #[test]
    fn record_the_blocks_found_by_p2pool() {
        use crate::disk::gupax_p2pool_api::GupaxP2poolApi;

        let dir = tempfile::tempdir().unwrap();
        let mut api = GupaxP2poolApi::temporary(dir.path());
        let payout = |xmr: &str, height: u64| payout_line("2026-10-01 10:00:00.1234", xmr, height);
        api.record_found_block(&payout("0.000000000002", 3500001))
            .unwrap();
        api.record_found_block(&payout("0.000000000005", 3500002))
            .unwrap();
        // Another block of the pool replaced the block 3,500,001.
        api.record_found_block(&payout("0.000000000030", 3500001))
            .unwrap();
        // The block that replaced the block 3,500,002 paid the user nothing.
        let no_payout = "NOTICE  2026-10-01 10:00:00.1234 P2Pool Your wallet 4AAA didn't get a payout in block 3500002";
        api.record_found_block(no_payout).unwrap();
        assert_eq!((api.payout_u64, api.xmr.to_u64()), (1, 30));
        assert_eq!(
            api.log,
            "2026-10-01 10:00:00.1234 | 0.000000000030 XMR | Block 3,500,001\n"
        );
        // The history was deleted.
        std::fs::remove_file(&api.path_log).unwrap();
        api.record_found_block(&payout("0.000000000004", 3500003))
            .unwrap();
        assert_eq!(
            std::fs::read_to_string(&api.path_log).unwrap(),
            "2026-10-01 10:00:00.1234 | 0.000000000004 XMR | Block 3,500,003\n"
        );
    }

    #[test]
    #[cfg(unix)]
    fn history_behind_a_link() {
        use crate::disk::gupax_p2pool_api::GupaxP2poolApi;

        let dir = tempfile::tempdir().unwrap();
        let mut api = GupaxP2poolApi::temporary(dir.path());
        // The history is a link to a file kept elsewhere.
        let target = dir.path().join("synced_log");
        std::fs::rename(&api.path_log, &target).unwrap();
        std::os::unix::fs::symlink(&target, &api.path_log).unwrap();
        let payout = |xmr: &str, height: u64| payout_line("2026-10-01 10:00:00.0000", xmr, height);
        api.record_found_block(&payout("0.000000000002", 3500001))
            .unwrap();
        assert!(api.path_log.is_symlink());
        assert_eq!(
            std::fs::read_to_string(&target).unwrap(),
            "2026-10-01 10:00:00.0000 | 0.000000000002 XMR | Block 3,500,001\n"
        );
        // The file behind the link is unreachable.
        let synced = std::fs::read_to_string(&target).unwrap();
        std::fs::remove_file(&target).unwrap();
        assert!(
            api.record_found_block(&payout("0.000000000003", 3500002))
                .is_err()
        );
        assert!(api.path_log.is_symlink());
        assert_eq!(api.payout_u64, 2);
        // Another block of the pool replaced the block 3,500,001.
        assert!(
            api.record_found_block(&payout("0.000000000030", 3500001))
                .is_err()
        );
        // The payouts are written once the file is back.
        std::fs::write(&target, synced).unwrap();
        api.record_found_block(&payout("0.000000000004", 3500003))
            .unwrap();
        assert_eq!(api.payout_u64, 3);
        assert_eq!(
            std::fs::read_to_string(&target).unwrap(),
            "2026-10-01 10:00:00.0000 | 0.000000000003 XMR | Block 3,500,002\n\
             2026-10-01 10:00:00.0000 | 0.000000000030 XMR | Block 3,500,001\n\
             2026-10-01 10:00:00.0000 | 0.000000000004 XMR | Block 3,500,003\n"
        );

        // Gupax starts while the file behind the link is unreachable.
        std::fs::remove_file(&target).unwrap();
        GupaxP2poolApi::create_all_files(dir.path()).unwrap();
        assert!(!target.exists());
        api.read_all_files_and_update().unwrap();
        assert_eq!(api.payout_u64, 0);
    }

    #[test]
    fn history_shared_by_rigs() {
        use crate::disk::gupax_p2pool_api::GupaxP2poolApi;

        let dir = tempfile::tempdir().unwrap();
        let mut rig_a = GupaxP2poolApi::temporary(dir.path());
        let mut rig_b = GupaxP2poolApi::temporary(dir.path());
        // This rig mines to the wallet of the rig A.
        let mut rig_c = GupaxP2poolApi::temporary(dir.path());
        let payout = |xmr: &str, height: u64| payout_line("2026-10-01 10:00:00.1234", xmr, height);
        // The block 3,500,001 paid the wallets of the rigs A and B.
        rig_a
            .record_found_block(&payout("0.000000000002", 3500001))
            .unwrap();
        rig_b
            .record_found_block(&payout("0.000000000030", 3500001))
            .unwrap();
        // The block 3,500,002 paid only the wallet of the rig A.
        rig_a
            .record_found_block(&payout("0.000000000005", 3500002))
            .unwrap();
        rig_c
            .record_found_block(&payout("0.000000000005", 3500002))
            .unwrap();
        let no_payout = "NOTICE  2026-10-01 10:00:00.1234 P2Pool Your wallet 4BBB didn't get a payout in block 3500002";
        rig_b.record_found_block(no_payout).unwrap();
        assert_eq!(
            std::fs::read_to_string(&rig_a.path_log).unwrap(),
            "2026-10-01 10:00:00.1234 | 0.000000000002 XMR | Block 3,500,001\n\
             2026-10-01 10:00:00.1234 | 0.000000000030 XMR | Block 3,500,001\n\
             2026-10-01 10:00:00.1234 | 0.000000000005 XMR | Block 3,500,002\n"
        );
    }

    #[test]
    fn history_written_by_rigs_at_once() {
        use crate::disk::gupax_p2pool_api::GupaxP2poolApi;

        let dir = tempfile::tempdir().unwrap();
        // Each rig mines to its own wallet.
        let rigs = [
            (GupaxP2poolApi::temporary(dir.path()), "0.000000000002"),
            (GupaxP2poolApi::temporary(dir.path()), "0.000000000030"),
        ];
        let path_log = rigs[0].0.path_log.clone();
        let heights = 3500000..3500050;
        // Both P2Pool announce each block at the same time.
        let announced = std::sync::Barrier::new(rigs.len());
        std::thread::scope(|scope| {
            for (mut rig, xmr) in rigs {
                let heights = heights.clone();
                let announced = &announced;
                scope.spawn(move || {
                    for height in heights {
                        let line = payout_line("2026-10-01 10:00:00.1234", xmr, height);
                        announced.wait();
                        rig.record_found_block(&line).unwrap();
                    }
                });
            }
        });
        let log = std::fs::read_to_string(path_log).unwrap();
        assert_eq!(log.lines().count(), 2 * heights.count());
    }

    #[test]
    fn history_edited_elsewhere() {
        use crate::disk::gupax_p2pool_api::GupaxP2poolApi;

        let dir = tempfile::tempdir().unwrap();
        let mut api = GupaxP2poolApi::temporary(dir.path());
        // The history was saved by hand without a final line break.
        let edited = "2026-10-01 10:00:00.1234 | 0.000000000002 XMR | Block 3,500,001";
        std::fs::write(&api.path_log, edited).unwrap();
        api.read_all_files_and_update().unwrap();
        let payout = |xmr: &str, height: u64| payout_line("2026-10-01 10:00:00.1234", xmr, height);
        api.record_found_block(&payout("0.000000000007", 3500002))
            .unwrap();
        // The history holds this payout 1 atomic unit lower.
        let truncated = "2026-10-01 10:00:00.1234 | 0.000496318619 XMR | Block 3,500,003\n";
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(&api.path_log)
            .unwrap();
        std::io::Write::write_all(&mut file, truncated.as_bytes()).unwrap();
        api.record_found_block(&payout("0.000496318620", 3500003))
            .unwrap();
        assert_eq!(
            std::fs::read_to_string(&api.path_log).unwrap(),
            format!(
                "{edited}\n2026-10-01 10:00:00.1234 | 0.000000000007 XMR | Block 3,500,002\n{truncated}"
            )
        );
        assert_eq!((api.payout_u64, api.xmr.to_u64()), (3, 496318628));
    }

    #[test]
    #[cfg(unix)]
    fn history_rewritten_in_place() {
        use crate::disk::gupax_p2pool_api::GupaxP2poolApi;
        use std::os::unix::fs::{MetadataExt, PermissionsExt};

        let dir = tempfile::tempdir().unwrap();
        let mut api = GupaxP2poolApi::temporary(dir.path());
        // The history is shared through a hard link, with the rights of its group.
        let shared = dir.path().join("shared_log");
        std::fs::hard_link(&api.path_log, &shared).unwrap();
        let rights = std::fs::Permissions::from_mode(0o660);
        std::fs::set_permissions(&shared, rights).unwrap();
        let payout = |xmr: &str, height: u64| payout_line("2026-10-01 10:00:00.1234", xmr, height);
        api.record_found_block(&payout("0.000000000002", 3500001))
            .unwrap();
        api.record_found_block(&payout("0.000000000005", 3500002))
            .unwrap();
        // Another block of the pool replaced the block 3,500,001.
        api.record_found_block(&payout("0.000000000030", 3500001))
            .unwrap();
        let file = std::fs::metadata(&api.path_log).unwrap();
        assert_eq!(file.ino(), std::fs::metadata(&shared).unwrap().ino());
        assert_eq!(file.mode() & 0o777, 0o660);
        assert_eq!(
            std::fs::read_to_string(&shared).unwrap(),
            "2026-10-01 10:00:00.1234 | 0.000000000005 XMR | Block 3,500,002\n\
             2026-10-01 10:00:00.1234 | 0.000000000030 XMR | Block 3,500,001\n"
        );
    }

    #[test]
    fn history_edited_outside_the_lock() {
        use crate::disk::gupax_p2pool_api::GupaxP2poolApi;
        use std::sync::{Arc, Mutex};
        use std::time::Duration;

        let dir = tempfile::tempdir().unwrap();
        let mut api = GupaxP2poolApi::temporary(dir.path());
        let payout = |xmr: &str, height: u64| payout_line("2026-10-01 10:00:00.1234", xmr, height);
        api.record_found_block(&payout("0.000000000002", 3500001))
            .unwrap();
        let api = Arc::new(Mutex::new(api));
        // Another Gupax is writing the history.
        let file = std::fs::File::open(&api.lock().unwrap().path_log).unwrap();
        file.lock().unwrap();
        // The block 3,500,001 was orphaned.
        let removed = std::thread::spawn({
            let api = Arc::clone(&api);
            move || GupaxP2poolApi::remove_payouts(&api, &[3500001], &[], &[]).unwrap()
        });
        std::thread::sleep(Duration::from_millis(100));
        // The GUI reads the history while the payout is removed.
        assert!(!removed.is_finished());
        assert!(api.try_lock().is_ok());
        // P2Pool announces a payout meanwhile.
        let announced = std::thread::spawn({
            let api = Arc::clone(&api);
            move || {
                let line = payout("0.000000000005", 3500002);
                api.lock().unwrap().record_found_block(&line).unwrap();
            }
        });
        std::thread::sleep(Duration::from_millis(100));
        drop(file);
        assert_eq!(removed.join().unwrap(), 1);
        announced.join().unwrap();
        let api = api.lock().unwrap();
        assert_eq!(
            api.log,
            "2026-10-01 10:00:00.1234 | 0.000000000005 XMR | Block 3,500,002\n"
        );
        assert_eq!(std::fs::read_to_string(&api.path_log).unwrap(), api.log);
    }

    #[test]
    fn convert_hash() {
        use crate::disk::status::Hash;
        let hash = 1.0;
        assert_eq!(Hash::convert(hash, Hash::Hash, Hash::Hash), 1.0);
        assert_eq!(Hash::convert(hash, Hash::Hash, Hash::Kilo), 0.001);
        assert_eq!(Hash::convert(hash, Hash::Hash, Hash::Mega), 0.000_001);
        assert_eq!(Hash::convert(hash, Hash::Hash, Hash::Giga), 0.000_000_001);
        let hash = 1.0;
        assert_eq!(Hash::convert(hash, Hash::Kilo, Hash::Hash), 1_000.0);
        assert_eq!(Hash::convert(hash, Hash::Kilo, Hash::Kilo), 1.0);
        assert_eq!(Hash::convert(hash, Hash::Kilo, Hash::Mega), 0.001);
        assert_eq!(Hash::convert(hash, Hash::Kilo, Hash::Giga), 0.000_001);
        let hash = 1.0;
        assert_eq!(Hash::convert(hash, Hash::Mega, Hash::Hash), 1_000_000.0);
        assert_eq!(Hash::convert(hash, Hash::Mega, Hash::Kilo), 1_000.0);
        assert_eq!(Hash::convert(hash, Hash::Mega, Hash::Mega), 1.0);
        assert_eq!(Hash::convert(hash, Hash::Mega, Hash::Giga), 0.001);
        let hash = 1.0;
        assert_eq!(Hash::convert(hash, Hash::Giga, Hash::Hash), 1_000_000_000.0);
        assert_eq!(Hash::convert(hash, Hash::Giga, Hash::Kilo), 1_000_000.0);
        assert_eq!(Hash::convert(hash, Hash::Giga, Hash::Mega), 1_000.0);
        assert_eq!(Hash::convert(hash, Hash::Giga, Hash::Giga), 1.0);
    }

    #[test]
    fn binary_paths_follow_a_moved_gupax_folder() {
        use crate::disk::into_absolute_path;
        use std::path::PathBuf;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.toml");
        let mut moved = State::new();
        let gupax = &mut moved.gupax;
        for absolute in [
            &mut gupax.absolute_p2pool_path,
            &mut gupax.absolute_xmrig_path,
            &mut gupax.absolute_xp_path,
            &mut gupax.absolute_node_path,
        ] {
            *absolute = PathBuf::from("/former/folder");
        }
        std::fs::write(&path, moved.to_string().unwrap()).unwrap();
        let here = |path: &String| into_absolute_path(path.clone()).unwrap();
        let follow = |gupax: crate::disk::state::Gupax| {
            assert_eq!(gupax.absolute_p2pool_path, here(&gupax.p2pool_path));
            assert_eq!(gupax.absolute_xmrig_path, here(&gupax.xmrig_path));
            assert_eq!(gupax.absolute_xp_path, here(&gupax.xmrig_proxy_path));
            assert_eq!(gupax.absolute_node_path, here(&gupax.node_path));
        };
        follow(State::get(&path).unwrap().gupax);
        State::save(&mut moved, &path).unwrap();
        let saved = std::fs::read_to_string(&path).unwrap();
        follow(State::from_str(&saved).unwrap().gupax);
    }

    #[test]
    fn saved_state_holds_no_remote_node_latency() {
        use crate::components::node::RemoteNode;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.toml");
        let mut state = State::new();
        state.p2pool.selected_remote_node = Some(RemoteNode {
            ip: [127, 0, 0, 1].into(),
            rpc: 18081,
            zmq: 18083,
            ms: 120,
        });
        State::save(&mut state, &path).unwrap();
        let saved = State::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(saved.p2pool.selected_remote_node.unwrap().ms, 0);
        // The P2Pool tab still shows it.
        assert_eq!(state.p2pool.selected_remote_node.unwrap().ms, 120);
    }

    #[test]
    fn p2pool_lacks_a_remote_node_only_when_it_would_use_one() {
        use crate::app::submenu_enum::SubmenuP2pool;

        let mut p2pool = State::new().p2pool;
        p2pool.selected_remote_node = None;
        p2pool.local_node = false;
        for submenu in [SubmenuP2pool::Simple, SubmenuP2pool::Crawler] {
            p2pool.submenu = submenu;
            assert!(p2pool.lacks_remote_node(), "{submenu:?}");
        }
        p2pool.local_node = true;
        assert!(!p2pool.lacks_remote_node());
        p2pool.local_node = false;
        p2pool.submenu = SubmenuP2pool::Advanced;
        assert!(!p2pool.lacks_remote_node());
        p2pool.submenu = SubmenuP2pool::Simple;
        p2pool.selected_remote_node = Some(crate::components::node::RemoteNode {
            ip: [198, 51, 100, 7].into(),
            rpc: 18089,
            zmq: 18084,
            ms: 0,
        });
        assert!(!p2pool.lacks_remote_node());
    }

    #[test]
    fn p2pool_uses_the_local_node_only_outside_the_advanced_mode() {
        use crate::app::submenu_enum::SubmenuP2pool;

        let mut p2pool = State::new().p2pool;
        p2pool.local_node = true;
        for submenu in [SubmenuP2pool::Simple, SubmenuP2pool::Crawler] {
            p2pool.submenu = submenu;
            assert!(p2pool.uses_local_node(), "{submenu:?}");
        }
        p2pool.submenu = SubmenuP2pool::Advanced;
        assert!(!p2pool.uses_local_node());
        p2pool.submenu = SubmenuP2pool::Simple;
        p2pool.local_node = false;
        assert!(!p2pool.uses_local_node());
    }
}
