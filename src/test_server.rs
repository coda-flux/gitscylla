//! A local stand-in for HTTP services, so tests never contact a real one.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub(crate) struct TestServer {
    pub(crate) url: String,
    requests: Arc<Mutex<Vec<String>>>,
    routes: Arc<Mutex<HashMap<String, (u16, String)>>>,
    /// The last page of every list, for a server that says so in a `Link` header.
    last_page: Arc<Mutex<Option<usize>>>,
}

impl TestServer {
    /// Answers one request with each `(status, body)` in order, then stops.
    pub(crate) fn start(responses: Vec<(u16, String)>) -> Self {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let log = requests.clone();
        std::thread::spawn(move || {
            for (status, body) in responses {
                let Ok((mut stream, _)) = listener.accept() else { return };
                let request = read_request(&mut stream);
                log.lock().unwrap().push(request);
                respond(&mut stream, status, &body);
            }
        });
        Self { url, requests, routes: Arc::default(), last_page: Arc::default() }
    }

    /// Answers any number of requests by path, in any order. Unknown paths get a 404.
    /// A path with a `?` also has to match the start of the query.
    pub(crate) fn with_routes(routes: &[(&str, &str)]) -> Self {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let server = Self {
            url: format!("http://{}", listener.local_addr().unwrap()),
            requests: Arc::default(),
            routes: Arc::default(),
            last_page: Arc::default(),
        };
        for (path, body) in routes {
            server.route(path, 200, body);
        }
        let (requests, routes, last_page) = (server.requests.clone(), server.routes.clone(), server.last_page.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let (requests, routes, last_page) = (requests.clone(), routes.clone(), *last_page.lock().unwrap());
                std::thread::spawn(move || {
                    let request = read_request(&mut stream);
                    let target = request.split(' ').nth(1).unwrap_or("").to_string();
                    requests.lock().unwrap().push(request);
                    let path = target.split('?').next().unwrap_or("");
                    let (status, body) = {
                        let routes = routes.lock().unwrap();
                        routes
                            .iter()
                            .find(|(route, _)| route.contains('?') && target.starts_with(route.as_str()))
                            .map(|(_, answer)| answer)
                            .or_else(|| routes.get(path))
                            .cloned()
                            .unwrap_or((404, String::new()))
                    };
                    let page = target.rsplit_once("&page=").and_then(|(_, page)| page.parse::<usize>().ok()).unwrap_or(1);
                    let link = last_page.map(|last| {
                        let next = if page < last { "<http://x/?page=2>; rel=\"next\", " } else { "" };
                        format!("Link: {next}<http://x/?page=1>; rel=\"first\", <http://x/?page={last}>; rel=\"last\"\r\n")
                    });
                    respond_with(&mut stream, status, &link.unwrap_or_default(), &body);
                });
            }
        });
        server
    }

    /// Names the next page in a `Link` header until this one.
    pub(crate) fn set_last_page(&self, last: usize) {
        *self.last_page.lock().unwrap() = Some(last);
    }

    pub(crate) fn route(&self, path: &str, status: u16, body: &str) {
        self.routes.lock().unwrap().insert(path.into(), (status, body.into()));
    }

    /// How many requests asked for exactly this path, ignoring the query.
    pub(crate) fn hits(&self, path: &str) -> usize {
        self.requests()
            .iter()
            .filter(|request| request.split([' ', '?']).nth(1) == Some(path))
            .count()
    }

    pub(crate) fn requests(&self) -> Vec<String> {
        self.requests.lock().unwrap().clone()
    }
}

/// Serves a bare repository to `git clone`, `fetch`, and `pull`, but only with this login.
/// An empty login lets everyone in.
pub(crate) fn serve_git(bare: &std::path::Path, login: &str) -> String {
    crate::git::run(&bare.to_string_lossy(), &["update-server-info"]).unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/repo.git", listener.local_addr().unwrap());
    let open = login.is_empty();
    let (bare, login) = (bare.to_path_buf(), format!("Authorization: Basic {login}\r\n"));
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let (bare, login) = (bare.clone(), login.clone());
            std::thread::spawn(move || {
                let request = read_request(&mut stream);
                if !request.contains(&login) && !open {
                    return respond(&mut stream, 401, "");
                }
                let path = request.split([' ', '?']).nth(1).unwrap_or("").trim_start_matches("/repo.git/");
                match std::fs::read(bare.join(path)) {
                    Ok(body) => respond(&mut stream, 200, body),
                    Err(_) => respond(&mut stream, 404, ""),
                }
            });
        }
    });
    url
}

fn respond(stream: &mut std::net::TcpStream, status: u16, body: impl AsRef<[u8]>) {
    respond_with(stream, status, "", body);
}

fn respond_with(stream: &mut std::net::TcpStream, status: u16, headers: &str, body: impl AsRef<[u8]>) {
    let body = body.as_ref();
    // The body of a redirect says where to go.
    let location = if status == 302 { format!("Location: {}\r\n", String::from_utf8_lossy(body)) } else { String::new() };
    let _ = write!(
        stream,
        "HTTP/1.1 {status} Test\r\n{location}{headers}WWW-Authenticate: Basic realm=\"test\"\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(body);
}

fn read_request(stream: &mut std::net::TcpStream) -> String {
    stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut request = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        let text = String::from_utf8_lossy(&request).into_owned();
        if let Some((head, body)) = text.split_once("\r\n\r\n") {
            let length = head
                .lines()
                .find_map(|line| line.to_ascii_lowercase().strip_prefix("content-length: ")?.parse().ok())
                .unwrap_or(0usize);
            if body.len() >= length {
                return text;
            }
        }
        match stream.read(&mut chunk) {
            Ok(read) if read > 0 => request.extend_from_slice(&chunk[..read]),
            _ => return text,
        }
    }
}
