# WebSocket control API

For a Stream Deck, scripts or compositor key binds.


`ws://127.0.0.1:4456` (localhost only, no auth yet). Send JSON; an optional `id` is echoed back.

```json
{"id":1,"type":"switch_scene","scene":"Just Chatting"}
{"type":"start_recording"}   {"type":"stop_recording"}   {"type":"toggle_recording"}
{"type":"start_stream"}      {"type":"start_stream","destination":"YouTube"}
{"type":"stop_stream"}       {"type":"stop_stream","destination":"TikTok"}
{"type":"set_mute","source":"Microphone","muted":true}
{"type":"toggle_mute","source":"Microphone"}
{"type":"get_state"}
{"type":"set_studio_mode","enabled":true}
{"type":"set_staged_scene","scene":"BRB"}   {"type":"transition"}
{"type":"set_transition","kind":"Stinger","duration_ms":800,"canvas":"portrait"}
{"type":"set_effect_enabled","layer":"Camera","effect":"Chroma key","enabled":false}
{"type":"undo"}   {"type":"redo"}
{"type":"start_replay"}  {"type":"stop_replay"}  {"type":"toggle_replay"}  {"type":"save_clip"}
{"type":"add_chapter","title":"Q&A"}
{"type":"action","name":"toggle_virtual_camera"}   // any hotkey action: scene:2, mute:Mic, go_live …
```

The reply is `{"id":1,"ok":true,"state":{"scenes":[…],"active_scene":"…","recording":false,"streaming":[…],"audio":[…],"studio_mode":false,"replay":false,"virtual_camera":false}}`.
From a shell: `weavr --action save_clip` (or `--action scene:2 --port 4456`); exit code 0 = done, 1 = Weavr refused (message on stderr), 3 = Weavr not reachable.
Quick test: `websocat ws://127.0.0.1:4456` and paste a line.
