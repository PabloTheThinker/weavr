//! `weavr --action <name>`: send one action to the running Weavr over the
//! control API and exit. Used by compositor key binds (Hyprland `bind = …
//! exec, weavr --action toggle_recording`), scripts and Stream Deck
//! "run command" buttons.

use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use tokio_tungstenite::tungstenite::Message;

use super::Response;

pub const USAGE: &str = "usage: weavr [--safe-mode] [--backend gl|vulkan] [--xwayland]\n\
       weavr [--action <name> [--port <port>]] [--list-actions]\n\
graphics: --safe-mode runs through XWayland (or OpenGL without X), --backend picks the wgpu backend,\n\
          --xwayland avoids native Wayland. Env: WEAVR_BACKEND=gl|vulkan, WEAVR_SAFE_MODE=1, WEAVR_XWAYLAND=1\n\
actions: toggle_recording start_recording stop_recording go_live end_stream toggle_replay save_clip\n\
         add_chapter toggle_virtual_camera scene:<n> mute:<source name>";

/// If the command line asks for a CLI action, run it and return the exit
/// code; None means "start the GUI".
pub fn run_from_args(args: &[String]) -> Option<i32> {
    let mut action = None;
    let mut port = None;
    let mut it = args.iter().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--action" | "-a" => action = it.next().cloned(),
            "--port" => port = it.next().and_then(|p| p.parse::<u16>().ok()),
            "--list-actions" => {
                for a in crate::hotkeys::Action::FIXED {
                    println!("{:24} {}", a.name(), a.label());
                }
                println!("{:24} Switch to scene n (1-based)", "scene:<n>");
                println!("{:24} Mute/unmute a source", "mute:<source>");
                return Some(0);
            }
            "--help" | "-h" => {
                println!("{USAGE}");
                return Some(0);
            }
            _ if a.starts_with("--action=") => action = Some(a["--action=".len()..].to_string()),
            _ => {}
        }
    }
    let action = action?;
    if crate::hotkeys::Action::parse(&action).is_none() {
        eprintln!("weavr: unknown action '{action}'\n{USAGE}");
        return Some(2);
    }
    let port = port.unwrap_or_else(|| {
        let paths = crate::config::ConfigPaths::new(crate::config::ConfigPaths::default_dir());
        let s: crate::config::Settings = crate::config::load_or_default(&paths.settings());
        s.control.port
    });
    Some(match send_action(port, &action) {
        Ok(r) if r.ok => 0,
        Ok(r) => {
            eprintln!("weavr: {}", r.error.unwrap_or_else(|| "failed".into()));
            1
        }
        Err(e) => {
            eprintln!("weavr: is Weavr running with the control API on port {port}? ({e:#})");
            3
        }
    })
}

/// Send `{"type":"action","name":…}` and wait for the reply (3 s).
pub fn send_action(port: u16, action: &str) -> anyhow::Result<Response> {
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    rt.block_on(async {
        let url = format!("ws://127.0.0.1:{port}");
        let (mut ws, _) = tokio::time::timeout(Duration::from_secs(2), tokio_tungstenite::connect_async(&url)).await??;
        let body = serde_json::json!({ "type": "action", "name": action }).to_string();
        ws.send(Message::Text(body.into())).await?;
        let reply = tokio::time::timeout(Duration::from_secs(4), ws.next()).await?.ok_or_else(|| anyhow::anyhow!("no reply"))??;
        let r: Response = serde_json::from_str(reply.to_text()?)?;
        let _ = ws.close(None).await;
        Ok(r)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(a: &[&str]) -> Vec<String> {
        std::iter::once("weavr").chain(a.iter().copied()).map(String::from).collect()
    }

    #[test]
    fn gui_unless_an_action_is_given() {
        assert_eq!(run_from_args(&args(&[])), None);
        assert_eq!(run_from_args(&args(&["--some-gui-flag"])), None);
        assert_eq!(run_from_args(&args(&["--action", "self_destruct"])), Some(2));
        assert_eq!(run_from_args(&args(&["--list-actions"])), Some(0));
        // Nothing listens on this port: "not reachable".
        assert_eq!(run_from_args(&args(&["--action=save_clip", "--port", "9"])), Some(3));
    }
}
