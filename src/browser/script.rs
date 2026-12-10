//! JavaScript snippets Weavr runs inside browser sources: custom CSS
//! injection, reload, and a small `window.obsstudio` shim so overlays
//! written for OBS (StreamElements, Streamlabs, many hand-made ones) see
//! the visibility events they expect.

/// id of the `<style>` element that holds the user's custom CSS.
pub const STYLE_ID: &str = "weavr-custom-css";

/// Encode a Rust string as a JavaScript string literal. JSON is a subset of
/// JS string syntax; U+2028/U+2029 and `</` are escaped as well so the
/// literal is also safe inside an inline `<script>`.
pub fn js_string(s: &str) -> String {
    let json = serde_json::to_string(s).expect("string serializes");
    json.replace('\u{2028}', "\\u2028").replace('\u{2029}', "\\u2029").replace("</", "<\\/")
}

/// Script that installs (or updates, or removes when `css` is empty) the
/// custom stylesheet. Idempotent: safe to run several times per load.
pub fn inject_css(css: &str) -> String {
    format!(
        "(function(){{var id={id};var css={css};function apply(){{var s=document.getElementById(id);\
if(!css){{if(s)s.remove();return;}}\
if(!s){{s=document.createElement('style');s.id=id;(document.head||document.documentElement).appendChild(s);}}\
if(s.textContent!==css)s.textContent=css;}}\
if(document.readyState==='loading'){{document.addEventListener('DOMContentLoaded',apply);}}else{{apply();}}}})();",
        id = js_string(STYLE_ID),
        css = js_string(css)
    )
}

/// Reload the page, bypassing the cache like OBS's "Refresh cache of current page".
pub fn reload() -> &'static str {
    "location.reload();"
}

/// Minimal `window.obsstudio` shim plus the visibility/active events OBS
/// fires. Overlays that do not check for it are unaffected.
pub fn obs_shim(visible: bool) -> String {
    format!(
        "(function(){{if(!window.obsstudio){{window.obsstudio={{pluginVersion:'2.24.0',weavr:true,\
getControlLevel:function(cb){{cb(1);}},getStatus:function(cb){{cb({{recording:false,streaming:false,replaybuffer:false,virtualcam:false}});}},\
getCurrentScene:function(cb){{cb({{name:'',width:0,height:0}});}}}};}}\
var v={v};if(window.__weavrVisible!==v){{window.__weavrVisible=v;\
window.dispatchEvent(new CustomEvent('obsSourceVisibleChanged',{{detail:{{visible:v}}}}));\
window.dispatchEvent(new CustomEvent('obsSourceActiveChanged',{{detail:{{active:v}}}}));}}}})();",
        v = if visible { "true" } else { "false" }
    )
}

/// Everything to run after a page (re)load.
pub fn on_load(css: &str, visible: bool) -> String {
    format!("{}\n{}", inject_css(css), obs_shim(visible))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn js_string_escapes() {
        assert_eq!(js_string("a\"b\\c\n"), r#""a\"b\\c\n""#);
        assert_eq!(js_string("</style><script>"), r#""<\/style><script>""#);
        assert_eq!(js_string("x\u{2028}y"), r#""x\u2028y""#);
    }

    #[test]
    fn css_is_embedded_safely() {
        let css = "body { background: rgba(0,0,0,0); } /* it's \"quoted\" */ </style>";
        let js = inject_css(css);
        assert!(js.contains(STYLE_ID));
        // The literal decodes back to the original CSS.
        let start = js.find("var css=").unwrap() + 8;
        let end = js[start..].find(";function apply").unwrap() + start;
        let lit = js[start..end].replace("<\\/", "</");
        let back: String = serde_json::from_str(&lit).unwrap();
        assert_eq!(back, css);
        // No raw closing tag that could break out of an inline script.
        assert!(!js.contains("</style>"));
    }

    #[test]
    fn empty_css_removes_style() {
        let js = inject_css("");
        assert!(js.contains("if(!css){if(s)s.remove();return;}"));
    }

    #[test]
    fn shim_carries_visibility() {
        assert!(obs_shim(true).contains("var v=true;"));
        assert!(obs_shim(false).contains("var v=false;"));
        assert!(on_load("a{}", true).contains("obsSourceVisibleChanged"));
    }
}
