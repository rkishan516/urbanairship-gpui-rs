//! What a scene gets from the app that adds `WebContent`.

use airship_gpui::{SceneExtensions, layout::model::MediaType, scene_view::HostNeed};
use airship_webview::WebContent;
use gpui::TestAppContext;

#[gpui::test]
fn videos_play_wherever_pages_show(cx: &mut TestAppContext) {
    let content = cx.update(WebContent::new);
    let shows_pages = content.provides(HostNeed::WebView);
    assert_eq!(shows_pages, content.is_available());
    for media_type in [MediaType::Video, MediaType::Youtube, MediaType::Vimeo] {
        let plays = content.provides(HostNeed::Video(media_type));
        assert_eq!(plays, shows_pages, "{media_type:?}");
    }
}
