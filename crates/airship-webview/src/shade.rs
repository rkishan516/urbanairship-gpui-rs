//! Half-transparent colours over a page. A web view cannot let through a colour that GPUI
//! paints over it, so the page shows the colour itself, above all else in it.

use std::fmt::Write;

use airship_gpui::scene_view::{HostPatch, HostShade};
use gpui::{Bounds, Pixels, Rgba, point};

/// A colour and where it lies, counted from the corner of the web view.
#[derive(Debug, Clone, PartialEq)]
pub struct Shade {
    patch: HostPatch,
    color: Rgba,
}

impl Shade {
    /// The shades that show on `web`, the lowest first.
    pub fn of(web: &HostPatch, shades: &[HostShade]) -> Vec<Self> {
        let from = |bounds: Bounds<Pixels>| Bounds {
            origin: bounds.origin - web.bounds.origin,
            size: bounds.size,
        };
        let shades = shades.iter();
        let shades = shades.filter(|it| it.color.a > 0. && it.patch.meets(web));
        shades
            .map(|HostShade { patch, color }| Self {
                patch: HostPatch {
                    bounds: from(patch.bounds),
                    visible: from(patch.visible),
                    corners: patch.corners.clamp_radii_for_quad_size(patch.bounds.size),
                },
                color: (*color).into(),
            })
            .collect()
    }

    fn style(&self) -> String {
        let HostPatch {
            bounds,
            visible,
            corners,
        } = self.patch;
        let Rgba { r, g, b, a } = self.color;
        let [r, g, b] = [r, g, b].map(|part| (part * 255.).round());
        let cut = visible.origin - bounds.origin;
        let rest = bounds.bottom_right() - visible.bottom_right();
        let mut style = String::new();
        write!(
            style,
            "all: initial; position: fixed; pointer-events: auto; \
             left: {}px; top: {}px; width: {}px; height: {}px; \
             border-radius: {}px {}px {}px {}px; clip-path: inset({}px {}px {}px {}px); \
             background: rgba({r}, {g}, {b}, {a})",
            f32::from(bounds.origin.x),
            f32::from(bounds.origin.y),
            f32::from(bounds.size.width),
            f32::from(bounds.size.height),
            f32::from(corners.top_left),
            f32::from(corners.top_right),
            f32::from(corners.bottom_right),
            f32::from(corners.bottom_left),
            f32::from(cut.y),
            f32::from(rest.x),
            f32::from(rest.y),
            f32::from(cut.x),
        )
        .expect("a text takes everything");
        style
    }
}

/// Whether one of the shades lies over all that shows of `web`, so that nobody can press it.
pub fn covers(web: &HostPatch, shades: &[HostShade]) -> bool {
    let (start, end) = (web.visible.origin, web.visible.bottom_right());
    // The last pixel is inside, its end is not.
    let end = end - point(Pixels::from(1.), Pixels::from(1.));
    shades.iter().any(|shade| {
        let visible = shade.patch.visible;
        visible.contains(&start) && visible.contains(&end)
    })
}

/// The script that makes a page show these shades and no others.
pub fn script(shades: &[Shade]) -> String {
    let styles: Vec<_> = shades.iter().map(Shade::style).collect();
    let styles = serde_json::Value::from(styles);
    format!("({SHOW})({styles});")
}

/// The styles are set one by one because the rules of a page can forbid a style attribute. A
/// popover lies over the dialogs of the page too.
const SHOW: &str = r##"function (styles) {
  "use strict";
  var root = document.documentElement;
  var old = document.querySelector("airship-shades");
  if (!(root instanceof HTMLElement) || (!old && !styles.length)) {
    return;
  }
  var all = document.createElement("airship-shades");
  all.setAttribute("aria-hidden", "true");
  all.setAttribute("popover", "manual");
  all.style.cssText = "all: initial; display: block; position: fixed; inset: 0; " +
    "pointer-events: none;";
  styles.forEach(function (style) {
    var shade = document.createElement("div");
    shade.style.cssText = style;
    all.appendChild(shade);
  });
  if (styles.length) {
    root.appendChild(all);
    if (all.showPopover) {
      all.showPopover();
    }
  }
  if (old) {
    old.remove();
  }
}"##;
