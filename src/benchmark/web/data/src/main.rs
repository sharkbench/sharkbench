use http_body_util::Full;
use hyper::body::Bytes;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Request, Response};
use hyper_util::rt::TokioIo;
use std::convert::Infallible;
use std::fs;
use std::sync::atomic::{AtomicU32, AtomicU8, Ordering};

/// Which variant of the documents is served.
#[derive(Clone, Copy)]
#[repr(u8)]
enum Mode {
    /// Serves the documents as they are.
    Valid,

    /// Serves the documents with a syntax error in the first entry.
    CorruptHead,

    /// Serves the documents with a syntax error after the last entry.
    CorruptTail,
}

/// The current [`Mode`], stored as `u8` because it is shared between all connections.
static MODE: AtomicU8 = AtomicU8::new(Mode::Valid as u8);

impl Mode {
    fn current() -> Mode {
        match MODE.load(Ordering::Relaxed) {
            value if value == Mode::Valid as u8 => Mode::Valid,
            value if value == Mode::CorruptHead as u8 => Mode::CorruptHead,
            value if value == Mode::CorruptTail as u8 => Mode::CorruptTail,
            value => unreachable!("Unknown mode: {value}"),
        }
    }

    /// Selects the document variant served from now on.
    fn set(self) -> Bytes {
        MODE.store(self as u8, Ordering::SeqCst);
        Bytes::from("OK")
    }
}

/// A document together with its corrupt variants.
/// The harness uses the corrupt variants to check that a benchmark parses the whole document:
/// a parser must fail, while a scan for the requested entry still succeeds.
struct Document {
    valid: Bytes,
    corrupt_head: Bytes,
    corrupt_tail: Bytes,
}

impl Document {
    fn load(path: &str) -> &'static Document {
        let json = fs::read_to_string(path).unwrap();

        // Turns the first number into an invalid one (`1` becomes `1-1`).
        // The structure stays intact, so only code that decodes the value notices it.
        let first_digit = json.find(|c: char| c.is_ascii_digit()).unwrap();
        let corrupt_head = format!("{}-1{}", &json[..=first_digit], &json[first_digit + 1..]);

        // Removes the closing brace of the document.
        let corrupt_tail = json[..json.rfind('}').unwrap()].to_string();

        Box::leak(Box::new(Document {
            valid: Bytes::from(json),
            corrupt_head: Bytes::from(corrupt_head),
            corrupt_tail: Bytes::from(corrupt_tail),
        }))
    }

    fn get(&self, mode: Mode) -> Bytes {
        match mode {
            Mode::Valid => self.valid.clone(),
            Mode::CorruptHead => self.corrupt_head.clone(),
            Mode::CorruptTail => self.corrupt_tail.clone(),
        }
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let element_file = Document::load("static/element.json");
    let shells_file = Document::load("static/shells.json");
    static COUNTER: AtomicU32 = AtomicU32::new(0);

    let listener = tokio::net::TcpListener::bind("0.0.0.0:5002").await.unwrap();

    loop {
        let (stream, _) = listener.accept().await?;
        let io = TokioIo::new(stream);

        tokio::task::spawn(async move {
            if let Err(err) = http1::Builder::new()
                .serve_connection(io, service_fn(|request: Request<hyper::body::Incoming>| async move {
                    let path: &str = request.uri().path();

                    let response = Response::builder()
                        .header("content-type", "application/json")
                        .body(Full::new(match path {
                            "/element.json" => {
                                COUNTER.fetch_add(1, Ordering::Relaxed);
                                element_file.get(Mode::current())
                            },
                            "/shells.json" => {
                                COUNTER.fetch_add(1, Ordering::Relaxed);
                                shells_file.get(Mode::current())
                            },
                            "/reset" => {
                                let value = COUNTER.load(Ordering::SeqCst);
                                COUNTER.store(0, Ordering::SeqCst);
                                Bytes::from(value.to_string())
                            }
                            "/mode/valid" => Mode::Valid.set(),
                            "/mode/corrupt-head" => Mode::CorruptHead.set(),
                            "/mode/corrupt-tail" => Mode::CorruptTail.set(),
                            _ => Bytes::from("404 Not Found".as_bytes()),
                        }))
                        .unwrap();

                    Ok::<Response<Full<Bytes>>, Infallible>(response)
                }))
                .await
            {
                eprintln!("Error serving connection: {:?}", err);
            }
        });
    }
}
