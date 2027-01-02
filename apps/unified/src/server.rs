//! Isolated PhiLive Server (PLS) headless runtime — zero GPU/window/audio/client initialization.

use anyhow::Result;
use prpr::{
    log,
    mirror::{
        ensure_started, get_local_lan_ip, get_valid_lan_ips, host_tournament_mode,
        list_hub_clients, set_studio_node_role, StudioNodeRole,
    },
    studio_bus::{
        connected_studio_counts, execute_studio_command_locally, start_studio_host_bus,
        StudioCommand, STUDIO_BUS_PORT, STUDIO_DISCOVERY_PORT,
    },
};
use tracing::info;

struct PlsCli {
    studio_port: u16,
    tournament: bool,
    once_status: bool,
    auth_secret: Option<String>,
    auth_token: Option<String>,
    require_auth: bool,
}

fn parse_cli(args: &[String]) -> PlsCli {
    let mut studio_port = STUDIO_BUS_PORT;
    let mut tournament = false;
    let mut once_status = false;
    let mut auth_secret: Option<String> = None;
    let mut auth_token: Option<String> = None;
    let mut require_auth = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--studio-port" | "--port" if i + 1 < args.len() => {
                if let Ok(p) = args[i + 1].parse::<u16>() {
                    if p > 0 {
                        studio_port = p;
                    }
                }
                i += 2;
            }
            "--auth-secret" if i + 1 < args.len() => {
                auth_secret = Some(args[i + 1].clone());
                i += 2;
            }
            "--auth-token" | "--token" if i + 1 < args.len() => {
                auth_token = Some(args[i + 1].clone());
                i += 2;
            }
            "--require-auth" => {
                require_auth = true;
                i += 1;
            }
            "--tournament" => {
                tournament = true;
                i += 1;
            }
            "--check" => {
                once_status = true;
                i += 1;
            }
            "--help" | "-h" => {
                println!(
                    "PhiLive Server (PLS)\n\nOptions:\n  --tournament            启动时进入赛事模式\n  --studio-port <PORT>    指定 StudioBus TCP 端口 (默认 {STUDIO_BUS_PORT})\n  --auth-secret <SECRET>  启用 HMAC-SHA256 鉴权密钥\n  --auth-token <TOKEN>    启用静态令牌鉴权\n  --require-auth          强制开启服务端鉴权"
                );
                std::process::exit(0);
            }
            _ => {
                i += 1;
            }
        }
    }
    PlsCli {
        studio_port,
        tournament,
        once_status,
        auth_secret,
        auth_token,
        require_auth,
    }
}

pub fn launch(args: &[String]) -> Result<()> {
    crate::attach_parent_console_if_needed();
    if let Ok(raw) = zstd::stream::decode_all(crate::EMBEDDED_ASSETS_ZST) {
        if !raw.is_empty() {
            prpr::embedded_assets::register_embedded_pack(raw);
        }
    }

    let cli = parse_cli(args);
    let app_dir = prpr::embedded_assets::desktop_app_dir("server");
    log::register_with_dir(app_dir.join("logs"));
    prpr::auth::init_server_auth(
        &app_dir,
        cli.auth_secret.clone(),
        cli.auth_token.clone(),
        cli.require_auth,
    );

    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()?;

    rt.block_on(async move {
        set_studio_node_role(StudioNodeRole::Server);
        ensure_started();
        if cli.tournament {
            execute_studio_command_locally(StudioCommand::SetTournamentMode(true));
        }

        let lan_ip = get_local_lan_ip();
        prpr::weblive::set_lan_ip(lan_ip.clone());
        prpr::weblive::start_server();
        start_studio_host_bus(cli.studio_port, true)?;

        let ver = option_env!("PHILIVE_VERSION").unwrap_or("0.4.0");
        info!("PhiLive Server (PLS) v{ver} 已启动");
        info!("本机 IP: {lan_ip} | PLC 端口: TCP :29483 / UDP :29481");
        info!(
            "StudioBus: TCP :{} / UDP :{STUDIO_DISCOVERY_PORT} | WebLive: http://{lan_ip}:{}",
            cli.studio_port,
            prpr::weblive::WEBLIVE_PORT
        );
        let nics = get_valid_lan_ips();
        if !nics.is_empty() {
            let formatted: Vec<String> = nics.into_iter().map(|(n, ip)| format!("{n}={ip}")).collect();
            info!("有效网卡: {}", formatted.join(", "));
        }

        if cli.once_status {
            return Ok(());
        }

        let mut last_summary = (usize::MAX, usize::MAX, usize::MAX, !host_tournament_mode());
        let mut ticker = tokio::time::interval(std::time::Duration::from_secs(5));
        loop {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {
                    info!("PLS 正在退出");
                    break;
                }
                _ = ticker.tick() => {
                    let cur_ip = get_local_lan_ip();
                    prpr::weblive::set_lan_ip(cur_ip);
                    let plc_online = list_hub_clients().iter().filter(|c| c.online).count();
                    let (plr_cnt, pld_cnt) = connected_studio_counts();
                    let tm = host_tournament_mode();
                    let summary = (plc_online, plr_cnt, pld_cnt, tm);
                    if summary != last_summary {
                        last_summary = summary;
                        info!(
                            "在线状态: PLC={} | PLR={} | PLD={} | 模式={}",
                            plc_online,
                            plr_cnt,
                            pld_cnt,
                            if tm { "赛事" } else { "普通" }
                        );
                    }
                }
            }
        }
        prpr::bili_open::shutdown_blocking();
        Ok(())
    })
}
