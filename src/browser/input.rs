//! Interaction with a browser source (the Interact window): engine-neutral
//! input events, egui → XKB key names, and view → page coordinates.

/// One input event for a page, in page (viewport) pixels.
#[derive(Debug, Clone, PartialEq)]
pub enum BrowserInput {
    MouseMove {
        x: f64,
        y: f64,
    },
    /// `button`: 1 = left, 2 = middle, 3 = right (X11/GStreamer numbering).
    MouseDown {
        button: i32,
        x: f64,
        y: f64,
    },
    MouseUp {
        button: i32,
        x: f64,
        y: f64,
    },
    /// Wheel deltas in "lines"; positive y scrolls down.
    Scroll {
        x: f64,
        y: f64,
        dx: f64,
        dy: f64,
    },
    /// An XKB keysym name ("Return", "a", "U20AC").
    Key {
        name: String,
        pressed: bool,
    },
}

/// Map a point inside the displayed image `view` (x, y, w, h in UI points)
/// to page pixels for a page of `page` size. Points outside are clamped to
/// the edge, so a drag that leaves the image still ends inside the page.
pub fn view_to_page(pos: (f32, f32), view: (f32, f32, f32, f32), page: (u32, u32)) -> (f64, f64) {
    let (vx, vy, vw, vh) = view;
    if vw <= 0.0 || vh <= 0.0 {
        return (0.0, 0.0);
    }
    let u = ((pos.0 - vx) / vw).clamp(0.0, 1.0) as f64;
    let v = ((pos.1 - vy) / vh).clamp(0.0, 1.0) as f64;
    let px = (u * page.0 as f64).min(page.0.saturating_sub(1) as f64);
    let py = (v * page.1 as f64).min(page.1.saturating_sub(1) as f64);
    (px.floor(), py.floor())
}

/// Largest rectangle of the page's aspect ratio that fits `avail` (w, h),
/// for laying out the Interact window image.
pub fn fit_size(page: (u32, u32), avail: (f32, f32)) -> (f32, f32) {
    let (pw, ph) = (page.0.max(1) as f32, page.1.max(1) as f32);
    let s = (avail.0 / pw).min(avail.1 / ph).max(0.0);
    (pw * s, ph * s)
}

pub fn egui_button(b: egui::PointerButton) -> i32 {
    match b {
        egui::PointerButton::Primary => 1,
        egui::PointerButton::Middle => 2,
        egui::PointerButton::Secondary => 3,
        egui::PointerButton::Extra1 => 8,
        egui::PointerButton::Extra2 => 9,
    }
}

/// XKB keysym name for a non-text egui key (navigation, editing, F-keys).
/// Printable characters come through [`char_keysym`] from text events.
pub fn egui_key_name(key: egui::Key) -> Option<&'static str> {
    use egui::Key::*;
    Some(match key {
        ArrowDown => "Down",
        ArrowLeft => "Left",
        ArrowRight => "Right",
        ArrowUp => "Up",
        Escape => "Escape",
        Tab => "Tab",
        Backspace => "BackSpace",
        Enter => "Return",
        Insert => "Insert",
        Delete => "Delete",
        Home => "Home",
        End => "End",
        PageUp => "Page_Up",
        PageDown => "Page_Down",
        F1 => "F1",
        F2 => "F2",
        F3 => "F3",
        F4 => "F4",
        F5 => "F5",
        F6 => "F6",
        F7 => "F7",
        F8 => "F8",
        F9 => "F9",
        F10 => "F10",
        F11 => "F11",
        F12 => "F12",
        _ => return None,
    })
}

/// XKB keysym name for a typed character: the legacy name for ASCII (what
/// `xkb_keysym_from_name` expects), `Uxxxx` for everything else.
pub fn char_keysym(c: char) -> String {
    let named = match c {
        ' ' => "space",
        '!' => "exclam",
        '"' => "quotedbl",
        '#' => "numbersign",
        '$' => "dollar",
        '%' => "percent",
        '&' => "ampersand",
        '\'' => "apostrophe",
        '(' => "parenleft",
        ')' => "parenright",
        '*' => "asterisk",
        '+' => "plus",
        ',' => "comma",
        '-' => "minus",
        '.' => "period",
        '/' => "slash",
        ':' => "colon",
        ';' => "semicolon",
        '<' => "less",
        '=' => "equal",
        '>' => "greater",
        '?' => "question",
        '@' => "at",
        '[' => "bracketleft",
        '\\' => "backslash",
        ']' => "bracketright",
        '^' => "asciicircum",
        '_' => "underscore",
        '`' => "grave",
        '{' => "braceleft",
        '|' => "bar",
        '}' => "braceright",
        '~' => "asciitilde",
        '\n' => "Return",
        '\t' => "Tab",
        _ => "",
    };
    if !named.is_empty() {
        return named.to_string();
    }
    if c.is_ascii_alphanumeric() {
        return c.to_string();
    }
    format!("U{:04X}", c as u32)
}

/// A typed string as press/release pairs.
pub fn text_events(text: &str) -> Vec<BrowserInput> {
    text.chars()
        .filter(|c| !c.is_control() || *c == '\n' || *c == '\t')
        .flat_map(|c| {
            let name = char_keysym(c);
            [BrowserInput::Key { name: name.clone(), pressed: true }, BrowserInput::Key { name, pressed: false }]
        })
        .collect()
}

/// The GStreamer navigation structure for an event (what `wpevideosrc`
/// consumes). Returned as (event name, fields) so it stays testable
/// without a GStreamer runtime.
pub fn gst_navigation_fields(ev: &BrowserInput) -> (&'static str, Vec<(&'static str, NavValue)>) {
    use NavValue::*;
    match ev {
        BrowserInput::MouseMove { x, y } => ("mouse-move", vec![("pointer_x", F(*x)), ("pointer_y", F(*y))]),
        BrowserInput::MouseDown { button, x, y } => ("mouse-button-press", vec![("button", I(*button)), ("pointer_x", F(*x)), ("pointer_y", F(*y))]),
        BrowserInput::MouseUp { button, x, y } => ("mouse-button-release", vec![("button", I(*button)), ("pointer_x", F(*x)), ("pointer_y", F(*y))]),
        BrowserInput::Scroll { x, y, dx, dy } => {
            ("mouse-scroll", vec![("pointer_x", F(*x)), ("pointer_y", F(*y)), ("delta_pointer_x", F(*dx)), ("delta_pointer_y", F(*dy))])
        }
        BrowserInput::Key { name, pressed } => (if *pressed { "key-press" } else { "key-release" }, vec![("key", S(name.clone()))]),
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum NavValue {
    F(f64),
    I(i32),
    S(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_view_to_page() {
        let view = (100.0, 50.0, 960.0, 540.0);
        assert_eq!(view_to_page((100.0, 50.0), view, (1920, 1080)), (0.0, 0.0));
        assert_eq!(view_to_page((580.0, 320.0), view, (1920, 1080)), (960.0, 540.0));
        assert_eq!(view_to_page((5000.0, -10.0), view, (1920, 1080)), (1919.0, 0.0));
        assert_eq!(view_to_page((1.0, 1.0), (0.0, 0.0, 0.0, 10.0), (100, 100)), (0.0, 0.0));
    }

    #[test]
    fn fits_aspect() {
        assert_eq!(fit_size((1920, 1080), (960.0, 960.0)), (960.0, 540.0));
        assert_eq!(fit_size((1080, 1920), (960.0, 960.0)), (540.0, 960.0));
    }

    #[test]
    fn key_names() {
        assert_eq!(egui_key_name(egui::Key::Enter), Some("Return"));
        assert_eq!(egui_key_name(egui::Key::Backspace), Some("BackSpace"));
        assert_eq!(egui_key_name(egui::Key::A), None);
        assert_eq!(char_keysym('a'), "a");
        assert_eq!(char_keysym('Z'), "Z");
        assert_eq!(char_keysym('7'), "7");
        assert_eq!(char_keysym(' '), "space");
        assert_eq!(char_keysym('@'), "at");
        assert_eq!(char_keysym('€'), "U20AC");
        assert_eq!(char_keysym('é'), "U00E9");
    }

    #[test]
    fn typing_makes_press_release_pairs() {
        let ev = text_events("hi!");
        assert_eq!(ev.len(), 6);
        assert_eq!(ev[0], BrowserInput::Key { name: "h".into(), pressed: true });
        assert_eq!(ev[5], BrowserInput::Key { name: "exclam".into(), pressed: false });
        assert!(text_events("\u{7}").is_empty());
    }

    #[test]
    fn navigation_structure() {
        let (n, f) = gst_navigation_fields(&BrowserInput::MouseDown { button: 1, x: 3.0, y: 4.0 });
        assert_eq!(n, "mouse-button-press");
        assert_eq!(f[0], ("button", NavValue::I(1)));
        let (n, f) = gst_navigation_fields(&BrowserInput::Key { name: "Return".into(), pressed: false });
        assert_eq!(n, "key-release");
        assert_eq!(f[0], ("key", NavValue::S("Return".into())));
    }
}
