//! GPUI widgets with no Airship knowledge, shared by every surface of the SDK.
//!
//! Everything here works inside any host app: overlays draw above the window
//! without the host wrapping its root view, and the only global effect is
//! [`init`], which binds keys in key contexts that only these widgets use, and
//! lets tab into a [`FocusScope`] while nothing has focus.

mod bidi;
mod button;
mod color;
mod covers;
mod focus;
mod focus_ring;
mod font_features;
mod keys;
mod layers;
mod modal;
mod outline;
mod over_pages;
mod painted;
mod presses;
#[cfg(test)]
mod probe;
mod remote_image;
mod rich_text;
mod round_box;
mod round_clip;
mod scroll_area;
mod scroll_style;
mod select;
mod text_input;
mod toast;
mod toggle;

pub use button::Button;
pub use color::{Scheme, parse_hex, parse_hex_alpha};
pub use focus::FocusScope;
#[doc(hidden)]
pub use focus::{
    focus_first, is_focus_before_scope, keeps_focus, not_focused_first, pressing_key,
    shown_on_focus, shown_on_tab, shows_focus_ring,
};
pub use focus_ring::FocusRing;
#[doc(hidden)]
pub use focus_ring::{RingLayer, focus_ring_layer};
pub use font_features::font_features;
#[doc(hidden)]
pub use layers::{Layer, Layers, is_covered};
pub use modal::{DismissReason, Modal};
pub use over_pages::{HostPatch, HostShade, OverPages, over_pages};
#[doc(hidden)]
pub use over_pages::{NativePlace, shade_over_pages};
#[doc(hidden)]
pub use presses::track_presses;
pub use remote_image::{
    ImageError, ImageFit, ImageLoader, ImageState, LoadedImage, PlacedImage, RemoteImage,
    RemoteImageEvent,
};
#[doc(hidden)]
pub use rich_text::text_baseline;
pub use rich_text::{DrawnText, RichText, SpanStyle, TextPlace, TextSelection, TextSpan};
#[doc(hidden)]
pub use round_box::{fit_radii, paint_box, paint_shape_box};
pub use round_clip::{Figure, Reach, RoundClip, paint_cut, paint_picture, round_clip};
pub use scroll_area::{BarPress, ScrollArea, ScrollState};
pub use scroll_style::{ScrollbarColors, ScrollbarWidth};
pub use select::{Select, SelectColors, SelectEvent, SelectOption};
pub use text_input::{InputColors, TextInput, TextInputEvent};
pub use toast::{Toast, ToastAlign, ToastDismissal, ToastEdge, ToastEvent, ToastOptions};
pub use toggle::{Toggle, ToggleStyle};

use gpui::{App, Global};

struct KeysBound;

impl Global for KeysBound {}

/// Binds the keys of these widgets, each in a key context of its own. While
/// nothing has focus, tab moves it into a [`FocusScope`] if there is one.
///
/// Call it once at startup, before opening a window. Later calls do nothing.
pub fn init(cx: &mut App) {
    if cx.has_global::<KeysBound>() {
        return;
    }
    cx.set_global(KeysBound);
    focus::bind_keys(cx);
    text_input::bind_keys(cx);
    select::bind_keys(cx);
    modal::bind_keys(cx);
}
