use super::{
    AirshipLayout, Background, BackgroundFill, ButtonContent, ButtonImage, ImageUrl, MediaType,
    StackItem, UrlSelector, View, ViewKind, resolve_url,
};
use crate::environment::Environment;

impl AirshipLayout {
    /// The addresses of the pictures that the scene opens with, on all of its pages, each once.
    /// `environment` is the one the scene opens in, as [`Self::environment`] gives it.
    ///
    /// A picture that only another state of the scene shows is not among them, and neither is a
    /// video.
    pub fn pictures(&self, environment: &Environment) -> Vec<&str> {
        let mut found = Vec::new();
        self.view.walk(&mut |view| {
            view.each_picture(&mut |url, selectors| {
                let url = resolve_url(url, selectors, environment);
                if !found.contains(&url) {
                    found.push(url);
                }
            });
        });
        found
    }
}

type FoundPicture<'a, 'b> = dyn FnMut(&'a str, &'a [UrlSelector]) + 'b;

impl View {
    /// The pictures that the view itself draws.
    fn each_picture<'a>(&'a self, found: &mut FoundPicture<'a, '_>) {
        match &self.kind {
            ViewKind::Media(media) if media.media_type == MediaType::Image => {
                found(&media.url, &media.url_selectors);
            }
            ViewKind::StackImageView(stack) => each_layer(&stack.items, found),
            ViewKind::Button(button) => match &button.content {
                ButtonContent::Image {
                    image: ButtonImage::Url(image),
                    ..
                } => each_url(image, found),
                ButtonContent::Stack { items, .. } => each_layer(items, found),
                _ => {}
            },
            _ => {}
        }
        for background in self.backgrounds() {
            if let BackgroundFill::Media(media) = &background.fill
                && media.media_type == MediaType::Image
            {
                found(&media.url, &media.url_selectors);
            }
        }
    }

    fn backgrounds(&self) -> &[Background] {
        match &self.kind {
            ViewKind::Container(it) => &it.backgrounds,
            ViewKind::LinearLayout(it) => &it.backgrounds,
            ViewKind::Grid(it) => &it.backgrounds,
            ViewKind::ScrollLayout(it) => &it.backgrounds,
            ViewKind::Pager(it) => &it.backgrounds,
            ViewKind::ToggleLayout(it) => &it.backgrounds,
            ViewKind::Button(it) => match &it.content {
                ButtonContent::Layout { backgrounds, .. } => backgrounds,
                _ => &[],
            },
            _ => &[],
        }
    }
}

fn each_layer<'a>(items: &'a [StackItem], found: &mut FoundPicture<'a, '_>) {
    for item in items {
        if let StackItem::ImageUrl(image) = item {
            each_url(image, found);
        }
    }
}

fn each_url<'a>(image: &'a ImageUrl, found: &mut FoundPicture<'a, '_>) {
    found(&image.url, &image.url_selectors);
}
