//! xdg-desktop-portal ScreenCast via ashpd. On Hyprland this is served by
//! xdg-desktop-portal-hyprland, which shows its own picker (hyprland-share-picker).

use std::any::Any;
use std::os::fd::OwnedFd;

use anyhow::{Context, Result};
use ashpd::desktop::screencast::{CursorMode, Screencast, SelectSourcesOptions, SourceType};
use ashpd::desktop::PersistMode;

pub struct PortalStream {
    pub node_id: u32,
    pub fd: OwnedFd,
    pub size: Option<(i32, i32)>,
    /// Store this and pass it next time to skip the picker.
    pub restore_token: Option<String>,
    /// Proxy + session; dropping them can end the cast, so the runtime keeps them.
    pub keepalive: Box<dyn Any + Send + Sync>,
}

pub async fn open_screencast(restore_token: Option<String>, show_cursor: bool) -> Result<PortalStream> {
    let proxy = Screencast::new().await.context("ScreenCast portal not available (is xdg-desktop-portal-hyprland running?)")?;
    let session = proxy.create_session(Default::default()).await.context("creating screencast session")?;
    let cursor = if show_cursor { CursorMode::EMBEDDED } else { CursorMode::HIDDEN };
    proxy
        .select_sources(
            &session,
            SelectSourcesOptions::default()
                .set_cursor_mode(cursor)
                .set_sources(SourceType::MONITOR | SourceType::WINDOW)
                .set_multiple(false)
                .set_restore_token(restore_token.as_deref())
                .set_persist_mode(PersistMode::ExplicitlyRevoked),
        )
        .await
        .context("selecting screencast sources")?;
    let streams = proxy
        .start(&session, None, Default::default())
        .await
        .context("starting screencast")?
        .response()
        .context("screencast was cancelled in the picker")?;
    let stream = streams.streams().first().cloned().context("portal returned no stream")?;
    let token = streams.restore_token().map(|s| s.to_string());
    let fd = proxy.open_pipe_wire_remote(&session, Default::default()).await.context("opening PipeWire remote")?;
    Ok(PortalStream {
        node_id: stream.pipe_wire_node_id(),
        fd,
        size: stream.size(),
        restore_token: token,
        keepalive: Box::new((proxy, session)),
    })
}
