//! A custom domain: the SDK knows one address, and a reverse proxy there passes everything on.

use std::{io, net::Ipv4Addr, sync::Arc, time::Duration};

use airship::{CustomEvent, Site, Transport};
use airship_core::{HttpRequest, HttpResponse, Method, ReqwestTransport};
use airship_mock_server::MockServer;
use parking_lot::Mutex;
use serde_json::{Value, json};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream, tcp::OwnedReadHalf},
    task::JoinHandle,
};
use url::Url;

use crate::support::{App, World};

/// Headers that describe one connection. Each side of the proxy sets its own.
const OF_THE_CONNECTION: [&str; 4] = [
    "connection",
    "content-length",
    "keep-alive",
    "transfer-encoding",
];

/// A reverse proxy at an address of its own, set up the way Airship asks for the CDN
/// of a custom domain: every path goes to the origin behind it, with all headers of the viewer. A
/// path in the address of the proxy is taken off, and anything outside of it is unknown.
/// It reads requests that announce their length, which is all the SDK sends.
struct Proxy {
    url: Url,
    relayed: Arc<Mutex<Vec<String>>>,
    accepting: JoinHandle<()>,
}

struct Relay {
    prefix: &'static str,
    origin: String,
    transport: ReqwestTransport,
    relayed: Arc<Mutex<Vec<String>>>,
}

struct Viewed {
    method: String,
    target: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Drop for Proxy {
    fn drop(&mut self) {
        self.accepting.abort();
    }
}

impl Proxy {
    async fn before(server: &MockServer, prefix: &'static str) -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let url = format!("http://{}{prefix}", listener.local_addr().unwrap());
        let relayed = Arc::<Mutex<Vec<String>>>::default();
        let relay = Arc::new(Relay {
            prefix,
            origin: server.url().to_owned(),
            transport: ReqwestTransport::new().unwrap(),
            relayed: relayed.clone(),
        });
        let accepting = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let relay = relay.clone();
                // A viewer that hangs up is no concern of the test.
                tokio::spawn(async move { drop(relay.serve(stream).await) });
            }
        });
        Self {
            url: url.parse().unwrap(),
            relayed,
            accepting,
        }
    }

    /// The method and path of every request that came in, sorted.
    fn relayed(&self) -> Vec<String> {
        let mut relayed = self.relayed.lock().clone();
        relayed.sort();
        relayed
    }
}

impl Relay {
    async fn serve(&self, stream: TcpStream) -> io::Result<()> {
        let (reading, mut writing) = stream.into_split();
        let mut reading = BufReader::new(reading);
        while let Some(viewed) = read(&mut reading).await? {
            let response = self.pass_on(viewed).await;
            writing.write_all(&written(response)).await?;
        }
        Ok(())
    }

    async fn pass_on(&self, viewed: Viewed) -> HttpResponse {
        let target = viewed.target.strip_prefix(self.prefix);
        let target = target.unwrap_or("/outside-of-the-proxy");
        let path = target.split('?').next().unwrap_or_default();
        self.relayed
            .lock()
            .push(format!("{} {path}", viewed.method));
        let status = |status| HttpResponse {
            status,
            ..HttpResponse::default()
        };
        let method = match viewed.method.as_str() {
            "GET" => Method::Get,
            "POST" => Method::Post,
            "PUT" => Method::Put,
            "DELETE" => Method::Delete,
            _ => return status(405),
        };
        let mut headers = viewed.headers;
        headers.retain(|(name, _)| !OF_THE_CONNECTION.contains(&name.as_str()));
        let request = HttpRequest {
            method,
            url: format!("{}{target}", self.origin),
            headers,
            body: (!viewed.body.is_empty()).then_some(viewed.body),
            timeout: Duration::from_secs(10),
        };
        let answered = self.transport.send(request).await;
        answered.unwrap_or_else(|_| status(502))
    }
}

async fn read(reading: &mut BufReader<OwnedReadHalf>) -> io::Result<Option<Viewed>> {
    let mut line = String::new();
    if reading.read_line(&mut line).await? == 0 {
        return Ok(None);
    }
    let mut request_line = line.split_whitespace().map(str::to_owned);
    let (Some(method), Some(target)) = (request_line.next(), request_line.next()) else {
        return Err(io::ErrorKind::InvalidData.into());
    };
    let mut headers = Vec::new();
    loop {
        line.clear();
        reading.read_line(&mut line).await?;
        let Some((name, value)) = line.trim_end().split_once(':') else {
            break;
        };
        headers.push((name.to_ascii_lowercase(), value.trim().to_owned()));
    }
    let length = headers
        .iter()
        .find(|(name, _)| name == "content-length")
        .and_then(|(_, length)| length.parse().ok());
    let mut body = vec![0; length.unwrap_or(0)];
    reading.read_exact(&mut body).await?;
    Ok(Some(Viewed {
        method,
        target,
        headers,
        body,
    }))
}

fn written(response: HttpResponse) -> Vec<u8> {
    let mut head = format!("HTTP/1.1 {} relayed\r\n", response.status);
    for (name, value) in &response.headers {
        if !OF_THE_CONNECTION.contains(&name.to_ascii_lowercase().as_str()) {
            head += &format!("{name}: {value}\r\n");
        }
    }
    // These two statuses never have a body, and may not announce one.
    if !matches!(response.status, 204 | 304) {
        head += &format!("content-length: {}\r\n", response.body.len());
    }
    head += "\r\n";
    [head.into_bytes(), response.body].concat()
}

/// A flag that the service decides, at a URL that it made up itself.
fn deferred_flag(url: &Url) -> Value {
    json!({ "feature_flags": [{
        "flag_id": "loyalty_offer",
        "created": "2025-12-01T09:00:00",
        "last_updated": "2025-12-01T09:00:00",
        "platforms": ["web"],
        "flag": {
            "name": "loyalty_offer",
            "type": "deferred",
            "reporting_metadata": { "flag_id": "loyalty_offer" },
            "deferred": { "url": url },
            "evaluation_options": { "ttl": 60000, "disallow_stale_value": false },
        },
    }] })
}

/// Checks that the service got all it has from the proxy, addressed to the custom domain.
///
/// Waits for the two to agree, because a request can be on its way from one to the other. One
/// that went around the proxy is never among the relayed ones, so the wait ends in a failure.
async fn all_came_through(app: &App, proxy: &Proxy) {
    app.until_true("match of what arrived with what was relayed", || {
        let requests = app.server.requests();
        let mut arrived: Vec<_> = requests
            .iter()
            .map(|it| format!("{} {}", it.method, it.path))
            .collect();
        arrived.sort();
        arrived == proxy.relayed()
    })
    .await;
    let requests = app.server.requests();
    let hosts: Vec<_> = requests.iter().map(|it| it.header("host")).collect();
    assert_eq!(hosts, vec![Some(proxy.url.authority()); hosts.len()]);
}

#[tokio::test]
async fn all_traffic_goes_through_the_reverse_proxy_of_a_custom_domain() {
    all_traffic_goes_through("").await;
}

#[tokio::test]
async fn all_traffic_goes_through_a_reverse_proxy_that_has_a_path() {
    all_traffic_goes_through("/airship").await;
}

async fn all_traffic_goes_through(prefix: &'static str) {
    let world = World::new().await;
    let proxy = Proxy::before(&world.server, prefix).await;
    // The URLs that Airship makes up carry the custom domain once Airship's support has committed
    // it to the project. The test below covers a URL that stays on another host.
    let made_up = |path: &str| proxy.url.join(&format!("{prefix}{path}")).unwrap();
    let flags = deferred_flag(&made_up("/deferred/flags/loyalty_offer"));
    world.server.set_remote_data_payload("feature_flags", flags);
    let config = json!({
        "metered_usage": { "enabled": true },
        "fetch_contact_remote_data": true,
        "additional_audience_check": { "enabled": true, "url": made_up("/audience-check") },
    });
    world.server.set_remote_data_payload("app_config", config);
    let app = world.launch_with(|config| config.site(Site::Custom(proxy.url.clone())));
    app.create_channel().await;

    let (channel, contact) = (app.airship.channel(), app.airship.contact());
    app.wait_for(contact.identify("user-1")).await.unwrap();
    let tags = channel.edit_tags();
    tags.add("device", ["early_access"]).apply().unwrap();
    app.wait_for(channel.subscriptions().list()).await.unwrap();
    let offer = app.airship.feature_flags().get("loyalty_offer");
    let offer = app.wait_for(offer).await.unwrap();
    assert_eq!(offer.data.unwrap()["points"], 250);

    // A scene of the fixtures waits for this event, and for the additional audience check.
    let analytics = app.airship.analytics();
    let tracked = analytics.track(CustomEvent::new("trip_completed"));
    app.wait_for(tracked).await.unwrap();
    let mut scene = app.next_display().await.open_scene();
    scene.tap("close");
    app.until_events("in_app_resolution", 1).await;
    app.until_true("the tag and the name", || {
        let tags = app.channel().tags;
        let is_tagged = tags
            .get("device")
            .is_some_and(|it| it.contains("early_access"));
        let contact = app.contact();
        is_tagged && contact.is_some_and(|it| it.named_user_id.as_deref() == Some("user-1"))
    })
    .await;

    let relayed = proxy.relayed();
    for request in [
        "POST /api/web-channels",
        "GET /api/remote-data/app/",
        "POST /api/contacts/identify/v2_web",
        "PUT /api/channels/sdk/batch/",
        "GET /api/subscription_lists/channels/",
        "POST /deferred/flags/loyalty_offer",
        "POST /audience-check",
        "POST /warp9/",
    ] {
        assert!(
            relayed.iter().any(|it| it.starts_with(request)),
            "{request}"
        );
    }
    all_came_through(&app, &proxy).await;
    app.finish().await;
}

#[tokio::test]
async fn a_url_on_a_host_that_is_not_airships_gets_no_request() {
    let world = World::new().await;
    let proxy = Proxy::before(&world.server, "").await;
    let app = world.launch_with(|config| config.site(Site::Custom(proxy.url.clone())));
    app.create_channel().await;

    // In the fixtures the flag, the message behind `points_redeemed` and the audience check, which
    // the scene behind `trip_completed` needs, are at the address of the service itself.
    let offer = app.airship.feature_flags().get("loyalty_offer");
    assert!(app.wait_for(offer).await.is_err());
    for event in ["points_redeemed", "trip_completed"] {
        let tracked = app.airship.analytics().track(CustomEvent::new(event));
        app.wait_for(tracked).await.unwrap();
        assert!(!app.has_display().await, "{event}");
    }
    all_came_through(&app, &proxy).await;
    for path in [
        "/deferred/flags/loyalty_offer",
        "/deferred/automations/loyalty_survey",
        "/audience-check",
    ] {
        assert!(app.server.requests_to(path).is_empty(), "{path}");
    }
    app.finish().await;
}
