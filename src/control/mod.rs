//! Local WebSocket control API on ws://127.0.0.1:<port> (default 4456).
//!
//! Requests are JSON objects with a `type` and an optional `id` that is
//! echoed back:
//! ```json
//! {"id": 1, "type": "switch_scene", "scene": "Just Chatting"}
//! {"type": "start_recording"}      {"type": "stop_recording"}   {"type": "toggle_recording"}
//! {"type": "start_stream"}         {"type": "start_stream", "destination": "YouTube"}
//! {"type": "stop_stream"}          {"type": "set_mute", "source": "Mic", "muted": true}
//! {"type": "toggle_mute", "source": "Mic"}   {"type": "get_state"}
//! {"type": "set_studio_mode", "enabled": true}   {"type": "set_staged_scene", "scene": "BRB"}
//! {"type": "transition"}   {"type": "set_transition", "kind": "Move", "duration_ms": 600}
//! {"type": "set_effect_enabled", "layer": "Camera", "effect": "Chroma key", "enabled": false}
//! {"type": "undo"}   {"type": "redo"}
//! {"type": "start_replay"}  {"type": "stop_replay"}  {"type": "toggle_replay"}  {"type": "save_clip"}
//! {"type": "add_chapter", "title": "Q&A"}   {"type": "action", "name": "toggle_virtual_camera"}
//! ```
//! Responses: `{"id": 1, "ok": true, "state": {...}}` or `{"ok": false, "error": "..."}`.
//! Only binds to localhost; there is no auth yet (TODO: token for LAN use).

pub mod cli;

use std::net::SocketAddr;
use std::sync::mpsc;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use tokio::net::TcpListener;
use tokio::sync::oneshot;
use tokio_tungstenite::tungstenite::Message;

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Request {
    GetState,
    /// Scene name (case-insensitive) or id.
    SwitchScene { scene: String },
    StartRecording,
    StopRecording,
    ToggleRecording,
    /// Destination name or id; omitted = all enabled destinations.
    StartStream {
        #[serde(default)]
        destination: Option<String>,
    },
    StopStream {
        #[serde(default)]
        destination: Option<String>,
    },
    /// Source name or id.
    SetMute { source: String, muted: bool },
    ToggleMute { source: String },
    /// Studio mode on/off.
    SetStudioMode { enabled: bool },
    /// Studio mode: stage a scene (name or id) in the preview; turns Studio
    /// mode on if needed.
    SetStagedScene { scene: String },
    /// Studio mode: send the staged scene live with the current transition.
    Transition,
    /// Change the transition. `kind`: Cut, Fade, Morph, Move, Stinger.
    /// `canvas`: "portrait" sets the Portrait canvas' own transition.
    SetTransition {
        #[serde(default)]
        kind: Option<String>,
        #[serde(default)]
        duration_ms: Option<u32>,
        #[serde(default)]
        canvas: Option<String>,
    },
    /// Turn one effect on a layer on/off. `effect` is its index in the stack
    /// or its name (e.g. "Chroma key"); `scene` defaults to the edited scene.
    SetEffectEnabled {
        #[serde(default)]
        scene: Option<String>,
        layer: String,
        effect: String,
        enabled: bool,
    },
    Undo,
    Redo,
    /// Replay buffer (v1.1).
    StartReplay,
    StopReplay,
    ToggleReplay,
    /// Save the last N seconds of the replay buffer as a clip.
    SaveClip,
    /// Chapter marker in the running recording.
    AddChapter {
        #[serde(default)]
        title: Option<String>,
    },
    /// Any hotkey action by name (see `hotkeys::Action`), e.g.
    /// "toggle_virtual_camera", "scene:2", "mute:Mic".
    Action { name: String },
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct Envelope {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<serde_json::Value>,
    #[serde(flatten)]
    pub request: Request,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct StateSnapshot {
    pub scenes: Vec<String>,
    pub active_scene: Option<String>,
    pub recording: bool,
    pub streaming: Vec<String>,
    pub audio: Vec<AudioState>,
    #[serde(default)]
    pub studio_mode: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub staged_scene: Option<String>,
    #[serde(default)]
    pub replay: bool,
    #[serde(default)]
    pub virtual_camera: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioState {
    pub source: String,
    pub muted: bool,
    pub gain_db: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Response {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<serde_json::Value>,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<StateSnapshot>,
}

impl Response {
    pub fn ok(state: StateSnapshot) -> Self {
        Self { ok: true, state: Some(state), ..Default::default() }
    }
    pub fn err(msg: impl Into<String>) -> Self {
        Self { ok: false, error: Some(msg.into()), ..Default::default() }
    }
}

/// Parse one text frame. Errors become an error response.
pub fn parse(text: &str) -> Result<Envelope, Box<Response>> {
    serde_json::from_str::<Envelope>(text).map_err(|e| Box::new(Response::err(format!("bad request: {e}"))))
}

/// A request waiting for the UI thread to handle it.
pub struct Pending {
    pub request: Request,
    pub reply: oneshot::Sender<Response>,
}

/// Start the server on the given tokio runtime. `wake` is called after each
/// request is queued so the UI repaints and processes it promptly.
pub fn spawn_server(
    rt: &tokio::runtime::Handle,
    port: u16,
    tx: mpsc::Sender<Pending>,
    wake: impl Fn() + Send + Sync + Clone + 'static,
) {
    rt.spawn(async move {
        let addr = SocketAddr::from(([127, 0, 0, 1], port));
        let listener = match TcpListener::bind(addr).await {
            Ok(l) => l,
            Err(e) => {
                tracing::error!("control API: cannot bind {addr}: {e}");
                return;
            }
        };
        tracing::info!("control API listening on ws://{addr}");
        loop {
            let Ok((stream, peer)) = listener.accept().await else { continue };
            let tx = tx.clone();
            let wake = wake.clone();
            tokio::spawn(async move {
                let Ok(mut ws) = tokio_tungstenite::accept_async(stream).await else { return };
                tracing::info!("control client connected: {peer}");
                while let Some(Ok(msg)) = ws.next().await {
                    let text = match msg {
                        Message::Text(t) => t.to_string(),
                        Message::Close(_) => break,
                        _ => continue,
                    };
                    let resp = match parse(&text) {
                        Err(r) => *r,
                        Ok(env) => {
                            let (rtx, rrx) = oneshot::channel();
                            if tx.send(Pending { request: env.request, reply: rtx }).is_err() {
                                break;
                            }
                            wake();
                            let mut r = match tokio::time::timeout(Duration::from_secs(3), rrx).await {
                                Ok(Ok(r)) => r,
                                _ => Response::err("timed out waiting for Weavr"),
                            };
                            r.id = env.id;
                            r
                        }
                    };
                    let body = serde_json::to_string(&resp).unwrap_or_else(|_| "{\"ok\":false}".into());
                    if ws.send(Message::Text(body.into())).await.is_err() {
                        break;
                    }
                }
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_requests() {
        let e = parse(r#"{"id": 7, "type": "switch_scene", "scene": "Intro"}"#).unwrap();
        assert_eq!(e.id, Some(serde_json::json!(7)));
        assert_eq!(e.request, Request::SwitchScene { scene: "Intro".into() });
        assert_eq!(parse(r#"{"type":"start_stream"}"#).unwrap().request, Request::StartStream { destination: None });
        assert_eq!(
            parse(r#"{"type":"set_mute","source":"Mic","muted":true}"#).unwrap().request,
            Request::SetMute { source: "Mic".into(), muted: true }
        );
        assert_eq!(parse(r#"{"type":"get_state"}"#).unwrap().request, Request::GetState);
        assert_eq!(
            parse(r#"{"type":"set_staged_scene","scene":"BRB"}"#).unwrap().request,
            Request::SetStagedScene { scene: "BRB".into() }
        );
        assert_eq!(parse(r#"{"type":"transition"}"#).unwrap().request, Request::Transition);
        assert_eq!(
            parse(r#"{"type":"set_transition","kind":"move","duration_ms":600}"#).unwrap().request,
            Request::SetTransition { kind: Some("move".into()), duration_ms: Some(600), canvas: None }
        );
        assert_eq!(
            parse(r#"{"type":"set_effect_enabled","layer":"Cam","effect":"Chroma key","enabled":false}"#).unwrap().request,
            Request::SetEffectEnabled { scene: None, layer: "Cam".into(), effect: "Chroma key".into(), enabled: false }
        );
        assert_eq!(parse(r#"{"type":"save_clip"}"#).unwrap().request, Request::SaveClip);
        assert_eq!(parse(r#"{"type":"add_chapter"}"#).unwrap().request, Request::AddChapter { title: None });
        assert_eq!(parse(r#"{"type":"action","name":"scene:2"}"#).unwrap().request, Request::Action { name: "scene:2".into() });
    }

    #[test]
    fn rejects_bad_requests() {
        let r = parse(r#"{"type":"self_destruct"}"#).unwrap_err();
        assert!(!r.ok);
        assert!(r.error.unwrap().contains("bad request"));
        assert!(parse("not json").is_err());
    }

    #[test]
    fn response_shape() {
        let mut r = Response::ok(StateSnapshot { recording: true, ..Default::default() });
        r.id = Some(serde_json::json!("abc"));
        let v: serde_json::Value = serde_json::from_str(&serde_json::to_string(&r).unwrap()).unwrap();
        assert_eq!(v["ok"], true);
        assert_eq!(v["id"], "abc");
        assert_eq!(v["state"]["recording"], true);
        assert!(v.get("error").is_none());
    }

    #[tokio::test]
    async fn end_to_end_over_websocket() {
        let rt = tokio::runtime::Handle::current();
        let (tx, rx) = mpsc::channel::<Pending>();
        // Answer requests on a plain thread like the UI would.
        std::thread::spawn(move || {
            while let Ok(p) = rx.recv() {
                let _ = p.reply.send(Response::ok(StateSnapshot { active_scene: Some(format!("{:?}", p.request)), ..Default::default() }));
            }
        });
        let port = 45_000 + (std::process::id() % 1000) as u16;
        spawn_server(&rt, port, tx, || {});
        let mut ws = None;
        for _ in 0..50 {
            if let Ok((s, _)) = tokio_tungstenite::connect_async(format!("ws://127.0.0.1:{port}")).await {
                ws = Some(s);
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let mut ws = ws.expect("server up");
        ws.send(Message::Text(r#"{"id":1,"type":"toggle_recording"}"#.into())).await.unwrap();
        let reply = ws.next().await.unwrap().unwrap();
        let v: serde_json::Value = serde_json::from_str(reply.to_text().unwrap()).unwrap();
        assert_eq!(v["id"], 1);
        assert_eq!(v["ok"], true);
        assert_eq!(v["state"]["active_scene"], "ToggleRecording");
    }
}
