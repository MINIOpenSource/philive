#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

#[cfg(not(target_os = "macos"))]
mod client;
mod dashboard;
mod hub;
mod player;
mod renderer;
mod server;

pub(crate) static EMBEDDED_ASSETS_ZST: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/unified_assets.zst"));
pub(crate) static SPLASH_ICON_64: &[u8] = include_bytes!("../../client-core/icon/big");
pub(crate) static ICON_SMALL: &[u8; 1024] = include_bytes!("../../client-core/icon/small");
pub(crate) static ICON_MEDIUM: &[u8; 4096] = include_bytes!("../../client-core/icon/medium");
pub(crate) static ICON_BIG: &[u8; 16384] = include_bytes!("../../client-core/icon/big");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ComponentMode {
    Hub,
    Dashboard,
    Player,
    Renderer,
    Server,
    #[cfg(not(target_os = "macos"))]
    Client,
}

#[cfg(target_os = "windows")]
pub(crate) fn attach_parent_console_if_needed() {
    #[link(name = "kernel32")]
    extern "system" {
        fn AttachConsole(process_id: u32) -> i32;
    }
    unsafe {
        let _ = AttachConsole(0xFFFF_FFFF);
    }
}

#[cfg(not(target_os = "windows"))]
pub(crate) fn attach_parent_console_if_needed() {}

fn print_usage() {
    attach_parent_console_if_needed();
    let ver = option_env!("PHILIVE_VERSION").unwrap_or("0.4.0");
    #[cfg(not(target_os = "macos"))]
    let client_line = "           --client,    -c       启动 PhiLive Client (PLC)\n";
    #[cfg(target_os = "macos")]
    let client_line = "";
    #[cfg(not(target_os = "macos"))]
    let client_example = "\n           PLU -c";
    #[cfg(target_os = "macos")]
    let client_example = "";
    println!(
        "PhiLive Unified (PLU) v{ver}\n\n\
         Usage: PLU <MODE> [COMPONENT OPTIONS...]\n\n\
         Modes (strictly isolated — only the selected component is initialized):\n\
           --hub,       -h       启动 PhiLive Hub (PLH)\n\
           --dashboard, -d       启动 PhiLive Dashboard (PLD)\n\
           --player,    -p       启动 PhiLive Player (PLP)\n\
           --renderer,  -r       启动 PhiLive Renderer (PLR)\n\
           --server,    -s       启动 PhiLive Server (PLS, 无头服务端；也兼容 -server)\n\
         {client_line}\
           --help,      -?       显示此帮助信息\n\n\
         Examples:\n\
           PLU -h --tournament\n\
           PLU -d --server 127.0.0.1:29485\n\
           PLU -r --server 127.0.0.1:29485\n\
           PLU -s --port 29485\n\
           PLU -p replay.rephi{client_example}"
    );
}

/// Parses the top-level component selector and strips ONLY that selector from `sub_args`,
/// so per-component flags (e.g. `-d --server 1.2.3.4` or `-p file.rephi -c chart.pez`)
/// never collide with the component selector.
fn parse_mode_and_sub_args() -> (Option<ComponentMode>, Vec<String>, bool) {
    let raw: Vec<String> = std::env::args().skip(1).collect();
    let mut mode: Option<ComponentMode> = None;
    let mut sub_args = Vec::with_capacity(raw.len());
    let mut show_help = false;

    for arg in raw {
        if mode.is_none() {
            match arg.as_str() {
                "--hub" | "-h" => {
                    mode = Some(ComponentMode::Hub);
                    continue;
                }
                "--dashboard" | "-d" => {
                    mode = Some(ComponentMode::Dashboard);
                    continue;
                }
                "--player" | "-p" => {
                    mode = Some(ComponentMode::Player);
                    continue;
                }
                "--renderer" | "-r" => {
                    mode = Some(ComponentMode::Renderer);
                    continue;
                }
                "--server" | "-server" | "-s" => {
                    mode = Some(ComponentMode::Server);
                    continue;
                }
                #[cfg(not(target_os = "macos"))]
                "--client" | "-c" => {
                    mode = Some(ComponentMode::Client);
                    continue;
                }
                #[cfg(target_os = "macos")]
                "--client" | "-c" => {
                    eprintln!("PLU on macOS does not include Client (PLC).");
                    std::process::exit(1);
                }
                "--help" | "-?" => {
                    show_help = true;
                    continue;
                }
                _ => {}
            }
        }
        sub_args.push(arg);
    }
    (mode, sub_args, show_help)
}

fn main() {
    let (mode, sub_args, show_help) = parse_mode_and_sub_args();
    if show_help {
        print_usage();
        return;
    }
    let Some(mode) = mode else {
        print_usage();
        return;
    };

    // Strict component isolation: ONLY the selected component's runtime, window,
    // network services, and subsystems are ever instantiated.
    match mode {
        ComponentMode::Hub => hub::launch(&sub_args),
        ComponentMode::Dashboard => dashboard::launch(&sub_args),
        ComponentMode::Player => player::launch(&sub_args),
        ComponentMode::Renderer => renderer::launch(&sub_args),
        ComponentMode::Server => {
            if let Err(err) = server::launch(&sub_args) {
                eprintln!("PhiLive Server fatal error: {err:?}");
                std::process::exit(1);
            }
        }
        #[cfg(not(target_os = "macos"))]
        ComponentMode::Client => client::launch(),
    }
}
