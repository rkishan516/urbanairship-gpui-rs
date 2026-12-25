//! The server of the pages and videos.

use std::{
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    sync::{Arc, Mutex},
    thread,
};

/// Serves `/clip.wav`, a short silence, `/long.wav`, one of two seconds, and the pages that a test gives it. A page tells
/// something with `say`.
#[derive(Clone)]
pub struct Server {
    pub address: String,
    pages: Arc<Mutex<Vec<(String, String)>>>,
    asked: Arc<Mutex<Vec<String>>>,
}

impl Server {
    pub fn start() -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("a port");
        let address = listener.local_addr().expect("an address");
        let server = Self {
            address: format!("http://{address}"),
            pages: Arc::default(),
            asked: Arc::default(),
        };
        let answering = server.clone();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let server = answering.clone();
                thread::spawn(move || {
                    // A browser that hangs up early is no news.
                    let _ = server.answer(stream);
                });
            }
        });
        server
    }

    /// The address of a page that runs `script`.
    pub fn page(&self, name: &str, script: &str) -> String {
        let text = format!(
            "<!doctype html><body><script>const say = (words) => \
             fetch('/say?' + encodeURIComponent(words));\n{script}</script>"
        );
        self.pages
            .lock()
            .expect("the pages")
            .push((format!("/{name}"), text));
        format!("{}/{name}", self.address)
    }

    /// Whether the server was asked for something with these words.
    pub fn heard(&self, words: &str) -> bool {
        let asked = self.asked.lock().expect("the requests");
        asked.iter().any(|path| path.contains(words))
    }

    fn answer(&self, mut stream: TcpStream) -> std::io::Result<()> {
        let mut request = String::new();
        let mut lines = BufReader::new(stream.try_clone()?);
        lines.read_line(&mut request)?;
        let mut line = String::new();
        while lines.read_line(&mut line)? > 2 {
            line.clear();
        }
        let path = request.split_whitespace().nth(1).unwrap_or_default();
        self.asked.lock().expect("the requests").push(path.into());
        let (kind, body) = if path == "/clip.wav" {
            ("audio/wav", silence(1))
        } else if path == "/long.wav" {
            ("audio/wav", silence(4))
        } else {
            let pages = self.pages.lock().expect("the pages");
            let page = pages.iter().find(|(name, _)| name == path);
            let text = page.map(|(_, text)| text.as_str()).unwrap_or_default();
            ("text/html", text.as_bytes().to_vec())
        };
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n\
             Connection: close\r\n\r\n",
            body.len()
        )?;
        stream.write_all(&body)
    }
}

/// So many halves of a second of a WAV file with one byte for each of 8000 samples a second.
fn silence(halves: u32) -> Vec<u8> {
    const RATE: u32 = 8000;
    let samples = halves * RATE / 2;
    let mut file = b"RIFF".to_vec();
    file.extend((36 + samples).to_le_bytes());
    file.extend(b"WAVEfmt ");
    file.extend(16_u32.to_le_bytes());
    file.extend([1_u16, 1].map(u16::to_le_bytes).concat());
    file.extend([RATE, RATE].map(u32::to_le_bytes).concat());
    file.extend([1_u16, 8].map(u16::to_le_bytes).concat());
    file.extend(b"data");
    file.extend(samples.to_le_bytes());
    file.resize(file.len() + samples as usize, 128);
    file
}
