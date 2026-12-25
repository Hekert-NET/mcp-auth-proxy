//! Private SMTP endpoint for Keycloak that hands every message to an HTTP mail API.
//! Reachable on the internal container network only: no TLS and no login, but a fixed sender and a
//! limit per recipient. Addresses and content are never logged: a mail can hold a sign-in link.
use super::*;
use mail_parser::MessageParser;
use sha2::{Digest, Sha256};
use std::{collections::VecDeque, future::Future, time::Instant};
use tokio::{
    io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader},
    net::TcpListener,
    sync::{Mutex, Semaphore},
    time::timeout,
};

const LINE_MAX: usize = 4096;
const MESSAGE_MAX: usize = 1024 * 1024;
const SESSIONS: usize = 20;
const STEP: Duration = Duration::from_secs(60);
const HOUR: Duration = Duration::from_secs(3600);
/// Sign-up and password reset are public, so a stranger can make us send mail.
const PER_RECIPIENT: usize = 6;
const PER_HOUR: usize = 200;

#[derive(Debug, PartialEq)]
struct Mail { to: String, subject: String, text: Option<String>, html: Option<String>, id: String }

#[derive(Debug, PartialEq)]
enum Outcome { Sent, Refused, Later }

#[derive(Default)]
struct Limiter { sent: VecDeque<(Instant, String)> }
impl Limiter {
    fn allow(&mut self, to: &str, now: Instant) -> bool {
        while self.sent.front().is_some_and(|(t, _)| now.duration_since(*t) >= HOUR) { self.sent.pop_front(); }
        let to = to.to_lowercase();
        if self.sent.len() >= PER_HOUR || self.sent.iter().filter(|(_, r)| *r == to).count() >= PER_RECIPIENT { return false; }
        self.sent.push_back((now, to));
        true
    }
}

fn api_url(value: &str) -> Result<Url, Error> {
    let base = Url::parse(value).map_err(|_| "Invalid MAIL_API_URL")?;
    // Plain HTTP only to a neighbouring container: such a name has no dot.
    let local = base.scheme() == "http" && base.host_str().is_some_and(|h| !h.contains(['.', ':']));
    if !local { checked_https(value)?; }
    Ok(base.join("/v1/berichten")?)
}

fn plain_address(a: &str) -> bool {
    let Some((local, domain)) = a.rsplit_once('@') else { return false };
    !local.is_empty() && domain.contains('.') && a.len() <= 254 && a.bytes().all(|b| b.is_ascii_graphic() && !b"<>,;:\"\\()[]".contains(&b))
}

fn parse(to: &str, raw: &[u8]) -> Option<Mail> {
    let m = MessageParser::default().parse(raw)?;
    // Only real parts: the parser otherwise derives one from the other.
    let part = |kind: &str| m.parts.iter().find(|p| {
        use mail_parser::MimeHeaders;
        p.content_type().is_some_and(|c| c.c_type.eq_ignore_ascii_case("text") && c.c_subtype.as_deref().is_some_and(|s| s.eq_ignore_ascii_case(kind)))
    }).and_then(|p| p.text_contents()).map(str::to_owned);
    let (text, html) = (part("plain"), part("html"));
    if text.is_none() && html.is_none() { return None; }
    let id = match m.message_id() { Some(i) => i.as_bytes().to_vec(), None => raw.to_vec() };
    Some(Mail { to: to.into(), subject: m.subject()?.trim().to_owned(), text, html,
        id: Sha256::digest([to.as_bytes(), b"\0", &id].concat()).iter().map(|b| format!("{b:02x}")).collect() })
}

/// One line up to LF, without the line ending. None: closed or too long.
async fn line<R: AsyncBufRead + Unpin>(r: &mut R) -> std::io::Result<Option<String>> {
    let mut b = Vec::new();
    let n = timeout(STEP, r.take(LINE_MAX as u64).read_until(b'\n', &mut b)).await.map_err(|_| std::io::ErrorKind::TimedOut)??;
    if n == 0 || !b.ends_with(b"\n") { return Ok(None); }
    Ok(Some(String::from_utf8_lossy(&b).trim_end_matches(['\r', '\n']).to_owned()))
}

/// Message content up to the line with a single dot. Some(None): too large, but read to the end.
async fn content<R: AsyncBufRead + Unpin>(r: &mut R) -> std::io::Result<Option<Option<Vec<u8>>>> {
    let (mut out, mut large) = (Vec::new(), false);
    loop {
        let mut l = Vec::new();
        let n = timeout(STEP, (&mut *r).take(MESSAGE_MAX as u64).read_until(b'\n', &mut l)).await.map_err(|_| std::io::ErrorKind::TimedOut)??;
        if n == 0 || !l.ends_with(b"\n") { return Ok(None); }
        if l == b".\r\n" { return Ok(Some((!large).then_some(out))); }
        if out.len() + l.len() > MESSAGE_MAX { large = true; out = Vec::new(); }
        if !large { out.extend_from_slice(if l[0] == b'.' { &l[1..] } else { &l }); }
    }
}

fn address(rest: &str) -> Option<&str> {
    let (_, r) = rest.split_once('<')?;
    r.split_once('>').map(|(a, _)| a)
}

async fn session<R, W, F, Fut>(r: &mut R, w: &mut W, deliver: F) -> std::io::Result<()>
where R: AsyncBufRead + Unpin, W: AsyncWrite + Unpin, F: Fn(Mail) -> Fut, Fut: Future<Output = Outcome> {
    w.write_all(b"220 mailer ESMTP\r\n").await?;
    let (mut from, mut to): (bool, Option<String>) = (false, None);
    while let Some(cmd) = line(r).await? {
        let upper = cmd.to_ascii_uppercase();
        let reply = if upper.starts_with("EHLO") { "250-mailer\r\n250-8BITMIME\r\n250 SIZE 1048576" }
            else if upper.starts_with("HELO") || upper == "NOOP" { "250 OK" }
            else if upper.starts_with("MAIL FROM:") { from = true; to = None; "250 OK" }
            else if upper.starts_with("RCPT TO:") {
                match address(&cmd) {
                    _ if !from => "503 MAIL first",
                    _ if to.is_some() => "452 One recipient per message",
                    Some(a) if plain_address(a) => { to = Some(a.to_owned()); "250 OK" }
                    _ => "553 Invalid recipient",
                }
            }
            else if upper == "RSET" { from = false; to = None; "250 OK" }
            else if upper == "QUIT" { w.write_all(b"221 Bye\r\n").await?; return Ok(()); }
            else if upper == "DATA" {
                match to.take() {
                    None => "503 RCPT first",
                    Some(rcpt) => {
                        w.write_all(b"354 Go ahead\r\n").await?;
                        let Some(raw) = content(r).await? else { return Ok(()) };
                        from = false;
                        match raw.map(|raw| parse(&rcpt, &raw)) {
                            None => "552 Message too large",
                            Some(None) => "554 Unreadable message",
                            Some(Some(mail)) => match deliver(mail).await {
                                Outcome::Sent => "250 Accepted",
                                Outcome::Refused => "554 Refused by the mail API",
                                Outcome::Later => "451 Mail API unavailable",
                            },
                        }
                    }
                }
            }
            else { "502 Not supported" };
        w.write_all(format!("{reply}\r\n").as_bytes()).await?;
    }
    Ok(())
}

struct Api { client: Client, url: Url, key: Zeroizing<String>, from: String, limiter: Mutex<Limiter> }

impl Api {
    fn body(&self, m: &Mail) -> serde_json::Value {
        json!({"van": self.from, "aan": [m.to], "onderwerp": m.subject, "tekst": m.text, "html": m.html, "sleutel": m.id})
    }
    async fn deliver(&self, m: Mail) -> Outcome {
        if !self.limiter.lock().await.allow(&m.to, Instant::now()) {
            eprintln!("mailer: dropped, hourly limit reached");
            // An error would show a stranger that this account exists.
            return Outcome::Sent;
        }
        let sent = self.client.post(self.url.clone()).bearer_auth(self.key.as_str()).json(&self.body(&m)).timeout(Duration::from_secs(20)).send().await;
        match sent.map(|r| r.status()) {
            Ok(s) if s.is_success() => { eprintln!("mailer: accepted"); Outcome::Sent }
            Ok(s) => {
                eprintln!("mailer: mail API answered {}", s.as_u16());
                if s.is_client_error() && s != StatusCode::TOO_MANY_REQUESTS { Outcome::Refused } else { Outcome::Later }
            }
            Err(_) => { eprintln!("mailer: mail API unreachable"); Outcome::Later }
        }
    }
}

pub async fn run() -> Result<(), Error> {
    let from = required("MAIL_FROM")?;
    if !plain_address(&from) { return Err("MAIL_FROM must be a plain address".into()); }
    let api = Arc::new(Api {
        client: Client::builder().redirect(reqwest::redirect::Policy::none()).connect_timeout(Duration::from_secs(5)).build()?,
        url: api_url(&required("MAIL_API_URL")?)?, key: Zeroizing::new(required("MAIL_API_KEY")?),
        from: format!("MCP Gateway <{from}>"), limiter: Mutex::default(),
    });
    let listener = TcpListener::bind("0.0.0.0:2525").await?;
    eprintln!("mailer: listening");
    let slots = Arc::new(Semaphore::new(SESSIONS));
    loop {
        let slot = slots.clone().acquire_owned().await?;
        let Ok((stream, _)) = listener.accept().await else { tokio::time::sleep(Duration::from_millis(100)).await; continue };
        let api = api.clone();
        tokio::spawn(async move {
            let _slot = slot;
            let (r, mut w) = stream.into_split();
            let _ = session(&mut BufReader::new(r), &mut w, |m| api.deliver(m)).await;
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const RAW: &str = "Message-ID: <1@x>\r\nSubject: =?UTF-8?Q?Caf=C3=A9?=\r\nMIME-Version: 1.0\r\nContent-Type: multipart/alternative; boundary=b\r\n\r\n--b\r\nContent-Type: text/plain; charset=UTF-8\r\n\r\nHi\r\n..dot\r\n--b\r\nContent-Type: text/html; charset=UTF-8\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\n<a href=3D\"https://x/?a=3D1\">go</a>\r\n--b--\r\n";

    async fn talk(input: &str, outcome: fn() -> Outcome) -> (Vec<Mail>, Vec<String>) {
        let got = std::sync::Mutex::new(vec![]);
        let mut out = vec![];
        session(&mut BufReader::new(input.as_bytes()), &mut out, |m| { got.lock().unwrap().push(m); async move { outcome() } }).await.unwrap();
        (got.into_inner().unwrap(), String::from_utf8(out).unwrap().lines().map(str::to_owned).collect())
    }

    #[tokio::test]
    async fn hands_over_text_html_and_recipient() {
        let input = format!("EHLO k\r\nMAIL FROM:<any@x.nl>\r\nRCPT TO:<jo@example.com>\r\nDATA\r\n{RAW}.\r\nQUIT\r\n");
        let (got, out) = talk(&input, || Outcome::Sent).await;
        assert_eq!(got.len(), 1);
        assert_eq!((got[0].to.as_str(), got[0].subject.as_str()), ("jo@example.com", "Café"));
        assert_eq!(got[0].text.as_deref().map(str::trim), Some("Hi\r\n.dot"));
        assert_eq!(got[0].html.as_deref().map(str::trim), Some("<a href=\"https://x/?a=1\">go</a>"));
        assert_eq!(got[0].id.len(), 64);
        assert_eq!(&out[out.len() - 2..], ["250 Accepted", "221 Bye"]);
        for (o, want) in [((|| Outcome::Later) as fn() -> Outcome, "451"), (|| Outcome::Refused, "554")] {
            assert!(talk(&input, o).await.1[7].starts_with(want));
        }
    }

    #[tokio::test]
    async fn refuses_bad_order_recipients_and_size() {
        let (got, out) = talk("RCPT TO:<a@b.nl>\r\nMAIL FROM:<x@y.nl>\r\nDATA\r\nRCPT TO:<a@b>\r\nRCPT TO:<a@b.nl>\r\nRCPT TO:<c@b.nl>\r\nSTARTTLS\r\n", || Outcome::Sent).await;
        assert!(got.is_empty());
        let codes: Vec<_> = out.iter().map(|l| &l[..3]).collect();
        assert_eq!(codes, ["220", "503", "250", "503", "553", "250", "452", "502"]);
        let big = format!("MAIL FROM:<x@y.nl>\r\nRCPT TO:<a@b.nl>\r\nDATA\r\n{}.\r\nNOOP\r\n", "x".repeat(998).add_crlf().repeat(1100));
        let (got, out) = talk(&big, || Outcome::Sent).await;
        assert!(got.is_empty());
        assert_eq!(&out[4..], ["552 Message too large", "250 OK"]);
        // A connection that drops halfway delivers nothing.
        assert!(talk("MAIL FROM:<x@y.nl>\r\nRCPT TO:<a@b.nl>\r\nDATA\r\nSubject: x\r\n\r\nhal", || Outcome::Sent).await.0.is_empty());
    }
    trait Crlf { fn add_crlf(self) -> String; }
    impl Crlf for String { fn add_crlf(self) -> String { self + "\r\n" } }

    #[test]
    fn limits_per_recipient_and_total() {
        let (mut l, t) = (Limiter::default(), Instant::now());
        assert!((0..PER_RECIPIENT).all(|_| l.allow("a@b.nl", t)));
        assert!(!l.allow("A@b.nl", t) && l.allow("c@b.nl", t));
        assert!(l.allow("a@b.nl", t + HOUR));
        let mut l = Limiter::default();
        assert!((0..PER_HOUR).all(|i| l.allow(&format!("{i}@b.nl"), t)));
        assert!(!l.allow("new@b.nl", t));
    }

    #[test]
    fn api_address() {
        assert_eq!(api_url("https://mail.example.com").unwrap().as_str(), "https://mail.example.com/v1/berichten");
        assert!(api_url("http://mail-test:18090").is_ok());
        for u in ["http://mail.example.com", "http://127.0.0.1", "ftp://x", ""] { assert!(api_url(u).is_err(), "{u}"); }
        assert!(plain_address("noreply@mcp.example.com") && !plain_address("A <a@b.nl>") && !plain_address("a@b"));
    }
}
