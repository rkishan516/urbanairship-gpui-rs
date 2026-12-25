use std::{sync::Arc, time::Duration};

use airship::{CoreContext, Error, Result, Transport};
use airship_core::{HttpRequest, HttpResponse, Method};
use airship_ui::ImageLoader;
use data_url::DataUrl;
use futures::FutureExt;
use url::Url;

const TIMEOUT: Duration = Duration::from_secs(30);
const MAX_REDIRECTS: usize = 5;

/// Loads images over the SDK's own connection.
pub(crate) fn image_loader(core: &CoreContext) -> ImageLoader {
    let (runtime, transport) = (core.runtime.clone(), core.transport.clone());
    Arc::new(move |url| {
        let transport = transport.clone();
        let image = runtime.run(async move { fetch(&*transport, &url).await });
        async move { Ok(image.await?) }.boxed()
    })
}

async fn fetch(transport: &dyn Transport, url: &str) -> Result<Vec<u8>> {
    if let Ok(inline) = DataUrl::process(url) {
        let bytes = inline.decode_to_vec();
        return bytes
            .map(|(bytes, _)| bytes)
            .map_err(|_| Error::InvalidValue("an image inside a layout is damaged".into()));
    }
    let mut url: Url = url.parse().map_err(|_| invalid(url))?;
    for _ in 0..=MAX_REDIRECTS {
        if !matches!(url.scheme(), "http" | "https") {
            return Err(invalid(url.as_str()));
        }
        let request = HttpRequest {
            method: Method::Get,
            url: url.to_string(),
            headers: Vec::new(),
            body: None,
            timeout: TIMEOUT,
        };
        let response = transport.send(request).await?;
        match redirect(&url, &response) {
            Some(next) => url = next,
            None => return Ok(response.into_success()?.body),
        }
    }
    Err(Error::Network(format!("too many redirects from {url}")))
}

fn redirect(from: &Url, response: &HttpResponse) -> Option<Url> {
    let is_redirect = matches!(response.status, 301 | 302 | 303 | 307 | 308);
    let location = response.header("location").filter(|_| is_redirect)?;
    from.join(location).ok()
}

fn invalid(url: &str) -> Error {
    Error::InvalidValue(format!("{url} is not the address of an image"))
}
