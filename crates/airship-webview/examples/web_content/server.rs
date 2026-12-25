//! A server on this machine for the pages that are the example's own.

use std::{
    fs,
    io::{self, BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    ops::Range,
    path::{Path, PathBuf},
    thread,
};

const BRIDGE_PAGE: &str = include_str!("bridge.html");

/// Serves `/bridge`, a page that calls the JavaScript bridge, and the file `video` as `/video`.
///
/// Returns the address of the server.
pub(crate) fn start(video: Option<PathBuf>) -> io::Result<String> {
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    let address = format!("http://{}", listener.local_addr()?);
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let video = video.clone();
            thread::spawn(move || {
                // A browser that hangs up early is no news.
                let _ = answer(stream, video.as_deref());
            });
        }
    });
    Ok(address)
}

fn answer(mut stream: TcpStream, video: Option<&Path>) -> io::Result<()> {
    let mut lines = BufReader::new(stream.try_clone()?).lines();
    let request = lines.next().transpose()?.unwrap_or_default();
    let mut range = None;
    for line in lines {
        let line = line?;
        let Some((name, value)) = line.split_once(':') else {
            break;
        };
        if name.eq_ignore_ascii_case("range") {
            range = Some(value.trim().to_owned());
        }
    }
    let path = request.split_whitespace().nth(1).unwrap_or_default();
    let path = path.split_once('?').map_or(path, |(path, _)| path);
    match (path, video) {
        ("/bridge", _) => send(
            &mut stream,
            "200 OK",
            "text/html; charset=utf-8",
            "",
            BRIDGE_PAGE.as_bytes(),
        ),
        ("/video", Some(video)) => {
            let bytes = fs::read(video)?;
            let kind = match video.extension().and_then(|extension| extension.to_str()) {
                Some("webm") => "video/webm",
                _ => "video/mp4",
            };
            // A player asks for a part of the file when it seeks, and to learn how long it is.
            match range.and_then(|range| part(&range, bytes.len())) {
                Some(part) => {
                    let total = bytes.len();
                    let last = part.end - 1;
                    let extra = format!("Content-Range: bytes {}-{last}/{total}\r\n", part.start);
                    send(
                        &mut stream,
                        "206 Partial Content",
                        kind,
                        &extra,
                        &bytes[part],
                    )
                }
                None => send(&mut stream, "200 OK", kind, "", &bytes),
            }
        }
        _ => send(
            &mut stream,
            "404 Not Found",
            "text/plain",
            "",
            b"nothing here",
        ),
    }
}

/// The bytes that a header such as `bytes=100-199` or `bytes=100-` asks for.
fn part(range: &str, total: usize) -> Option<Range<usize>> {
    let (first, last) = range.strip_prefix("bytes=")?.split_once('-')?;
    let first: usize = first.parse().ok()?;
    let last = match last {
        "" => total.checked_sub(1)?,
        last => last.parse::<usize>().ok()?.min(total.checked_sub(1)?),
    };
    (first <= last).then_some(first..last + 1)
}

fn send(
    stream: &mut TcpStream,
    status: &str,
    kind: &str,
    extra: &str,
    body: &[u8],
) -> io::Result<()> {
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n\
         Accept-Ranges: bytes\r\nCache-Control: no-store\r\nConnection: close\r\n{extra}\r\n",
        body.len()
    )?;
    stream.write_all(body)
}
