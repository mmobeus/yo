//! A WebSocket client, as little of one as Codex's app-server needs (see
//! "Background sessions" in the design): the opening handshake over a
//! stream yo already connected, and text messages each way. Written by
//! hand rather than pulled in as a crate, as yo's randomness is.
//!
//! The stream is a Unix socket yo checked is its own before connecting
//! ([`crate::harness::codex::server`]), so the handshake only checks the
//! server switched protocols: `Sec-WebSocket-Accept` guards against
//! caching proxies, which a local socket doesn't have.
//!
//! [`Conn`] doesn't reach the outside itself: the stream, and the masks
//! a client must put on its frames, come from [`crate::sys`].

use std::io::{self, Read, Write};

/// The most a message may hold. A server sending more is broken, or
/// isn't Codex's.
const MAX_MESSAGE: usize = 64 << 20;

const OP_CONT: u8 = 0x0;
const OP_TEXT: u8 = 0x1;
const OP_BINARY: u8 = 0x2;
const OP_CLOSE: u8 = 0x8;
const OP_PING: u8 = 0x9;
const OP_PONG: u8 = 0xA;

/// A WebSocket connection over `S`.
pub struct Conn<S> {
    stream: S,
    /// What's been read and not yet made into a frame.
    buf: Vec<u8>,
    /// The fragments of a message not yet finished.
    partial: Vec<u8>,
    closed: bool,
}

/// The request that opens a connection: `key` is 16 random bytes.
pub fn request(key: [u8; 16]) -> String {
    format!(
        "GET / HTTP/1.1\r\nHost: localhost\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {}\r\nSec-WebSocket-Version: 13\r\n\r\n",
        base64(&key)
    )
}

impl<S: Read + Write> Conn<S> {
    /// Opens the connection over `stream`: sends [`request`] and reads the
    /// answer, which must switch protocols.
    pub fn open(mut stream: S, key: [u8; 16]) -> io::Result<Self> {
        stream.write_all(request(key).as_bytes())?;
        let mut buf = Vec::new();
        let mut chunk = [0u8; 4096];
        let end = loop {
            if let Some(i) = find(&buf, b"\r\n\r\n") {
                break i + 4;
            }
            if buf.len() > 16 << 10 {
                return Err(bad("the server's answer to the handshake is too long"));
            }
            let n = stream.read(&mut chunk)?;
            if n == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "the server closed the connection during the handshake",
                ));
            }
            buf.extend_from_slice(&chunk[..n]);
        };
        let head = String::from_utf8_lossy(&buf[..end]);
        let status = head.lines().next().unwrap_or_default();
        if status.split_whitespace().nth(1) != Some("101") {
            return Err(bad(&format!(
                "the server refused the WebSocket handshake ({})",
                status.trim()
            )));
        }
        Ok(Conn {
            stream,
            buf: buf[end..].to_vec(),
            partial: Vec::new(),
            closed: false,
        })
    }

    /// Sends `text` as one message, masked with `mask`.
    pub fn send(&mut self, text: &str, mask: [u8; 4]) -> io::Result<()> {
        self.stream
            .write_all(&frame(OP_TEXT, text.as_bytes(), mask))
    }

    /// The next text message. `Ok(None)`: the stream's read timed out
    /// first (what's been read so far is kept for the next call). Pings
    /// are answered (masked with `mask`) on the way; a close, or the
    /// stream ending, is an `UnexpectedEof` error.
    pub fn recv(&mut self, mask: [u8; 4]) -> io::Result<Option<String>> {
        loop {
            if self.closed {
                return Err(eof());
            }
            while let Some((fin, op, payload, used)) = parse(&self.buf)? {
                self.buf.drain(..used);
                match op {
                    OP_TEXT | OP_BINARY | OP_CONT => {
                        if self.partial.len() + payload.len() > MAX_MESSAGE {
                            return Err(bad("the server sent a message too large"));
                        }
                        self.partial.extend_from_slice(&payload);
                        if fin {
                            let m = std::mem::take(&mut self.partial);
                            return String::from_utf8(m)
                                .map(Some)
                                .map_err(|_| bad("the server sent a message that isn't text"));
                        }
                    }
                    OP_PING => self.stream.write_all(&frame(OP_PONG, &payload, mask))?,
                    OP_PONG => {}
                    OP_CLOSE => {
                        self.closed = true;
                        return Err(eof());
                    }
                    _ => return Err(bad("the server sent a frame of an unknown kind")),
                }
            }
            let mut chunk = [0u8; 16 << 10];
            match self.stream.read(&mut chunk) {
                Ok(0) => {
                    self.closed = true;
                    return Err(eof());
                }
                Ok(n) => self.buf.extend_from_slice(&chunk[..n]),
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) =>
                {
                    return Ok(None);
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
    }

    /// The stream, for setting its timeouts.
    pub fn stream(&self) -> &S {
        &self.stream
    }
}

/// A client's frame: final, masked.
pub fn frame(op: u8, payload: &[u8], mask: [u8; 4]) -> Vec<u8> {
    let mut f = Vec::with_capacity(payload.len() + 14);
    f.push(0x80 | op);
    let n = payload.len();
    if n < 126 {
        f.push(0x80 | u8::try_from(n).unwrap_or(0));
    } else if let Ok(n16) = u16::try_from(n) {
        f.push(0x80 | 126);
        f.extend_from_slice(&n16.to_be_bytes());
    } else {
        f.push(0x80 | 127);
        f.extend_from_slice(&(n as u64).to_be_bytes());
    }
    f.extend_from_slice(&mask);
    f.extend(payload.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]));
    f
}

/// A frame [`parse`] read: whether it's final, its opcode, its payload
/// (unmasked) and how many bytes it took.
type Frame = (bool, u8, Vec<u8>, usize);

/// The first whole frame in `buf`. `None`: not all here yet.
fn parse(buf: &[u8]) -> io::Result<Option<Frame>> {
    if buf.len() < 2 {
        return Ok(None);
    }
    let fin = buf[0] & 0x80 != 0;
    let op = buf[0] & 0x0f;
    let masked = buf[1] & 0x80 != 0;
    let mut at = 2;
    let len = match buf[1] & 0x7f {
        126 => {
            let Some(b) = buf.get(2..4) else {
                return Ok(None);
            };
            at = 4;
            usize::from(u16::from_be_bytes([b[0], b[1]]))
        }
        127 => {
            let Some(b) = buf.get(2..10) else {
                return Ok(None);
            };
            at = 10;
            let mut x = [0u8; 8];
            x.copy_from_slice(b);
            usize::try_from(u64::from_be_bytes(x)).unwrap_or(usize::MAX)
        }
        n => usize::from(n),
    };
    if len > MAX_MESSAGE {
        return Err(bad("the server sent a frame too large"));
    }
    let mask = if masked {
        let Some(m) = buf.get(at..at + 4) else {
            return Ok(None);
        };
        at += 4;
        Some([m[0], m[1], m[2], m[3]])
    } else {
        None
    };
    let Some(p) = buf.get(at..at + len) else {
        return Ok(None);
    };
    let payload = match mask {
        Some(m) => p.iter().enumerate().map(|(i, b)| b ^ m[i % 4]).collect(),
        None => p.to_vec(),
    };
    Ok(Some((fin, op, payload, at + len)))
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

fn bad(why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why.to_string())
}

fn eof() -> io::Error {
    io::Error::new(
        io::ErrorKind::UnexpectedEof,
        "the server closed the connection",
    )
}

/// Standard base64, padded.
pub fn base64(b: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity(b.len().div_ceil(3) * 4);
    for c in b.chunks(3) {
        let n = (u32::from(c[0]) << 16)
            | (u32::from(*c.get(1).unwrap_or(&0)) << 8)
            | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= c.len() {
                s.push(char::from(A[((n >> (18 - 6 * i)) & 63) as usize]));
            } else {
                s.push('=');
            }
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    /// A stream that reads `input` (in pieces of at most `step` bytes, then
    /// a timeout once it's used up) and keeps what's written.
    struct Pipe {
        input: Cursor<Vec<u8>>,
        step: usize,
        written: Vec<u8>,
    }

    impl Pipe {
        fn new(input: Vec<u8>, step: usize) -> Self {
            Pipe {
                input: Cursor::new(input),
                step,
                written: Vec::new(),
            }
        }
    }

    impl Read for Pipe {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let left = self.input.get_ref().len() as u64 - self.input.position();
            if left == 0 {
                return Err(io::Error::new(io::ErrorKind::WouldBlock, "timed out"));
            }
            let n = buf.len().min(self.step);
            self.input.read(&mut buf[..n])
        }
    }

    impl Write for Pipe {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.written.extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    const OK: &[u8] = b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: x\r\n\r\n";

    /// A server's frame: unmasked.
    fn server(fin: bool, op: u8, payload: &[u8]) -> Vec<u8> {
        let mut f = frame(op, payload, [0; 4]);
        f[0] = if fin { 0x80 | op } else { op };
        // Drop the mask bit and the (zero) mask.
        f[1] &= 0x7f;
        let at = match f[1] {
            126 => 4,
            127 => 10,
            _ => 2,
        };
        f.drain(at..at + 4);
        f
    }

    #[test]
    fn base64_as_the_rfc_has_it() {
        for (raw, want) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(base64(raw.as_bytes()), want);
        }
        // The RFC 6455 example key.
        let key = *b"the sample nonce";
        assert_eq!(base64(&key), "dGhlIHNhbXBsZSBub25jZQ==");
    }

    #[test]
    fn the_handshake_asks_to_upgrade_and_needs_101() {
        let mut c = Conn::open(Pipe::new(OK.to_vec(), 7), *b"the sample nonce").unwrap();
        let sent = String::from_utf8(c.stream().written.clone()).unwrap();
        assert!(sent.starts_with("GET / HTTP/1.1\r\n"), "{sent}");
        assert!(sent.contains("Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n"));
        assert!(sent.contains("Upgrade: websocket\r\n"));
        assert!(sent.ends_with("\r\n\r\n"));
        // Nothing more to read: a timeout, not an error.
        assert_eq!(c.recv([1, 2, 3, 4]).unwrap(), None);

        let refused = b"HTTP/1.1 400 Bad Request\r\n\r\n".to_vec();
        let e = Conn::open(Pipe::new(refused, 64), [0; 16]).err().unwrap();
        assert!(e.to_string().contains("400 Bad Request"), "{e}");
        let short = b"HTTP/1.1 101".to_vec();
        assert!(Conn::open(Pipe::new(short, 64), [0; 16]).is_err());
    }

    #[test]
    fn frames_are_masked_and_sized_as_the_rfc_says() {
        let mask = [0x37, 0xfa, 0x21, 0x3d];
        // RFC 6455 5.7: a masked "Hello".
        assert_eq!(
            frame(OP_TEXT, b"Hello", mask),
            [
                0x81, 0x85, 0x37, 0xfa, 0x21, 0x3d, 0x7f, 0x9f, 0x4d, 0x51, 0x58
            ]
        );
        for (n, head) in [(125, 2), (126, 4), (65_535, 4), (65_536, 10)] {
            let f = frame(OP_TEXT, &vec![b'a'; n], mask);
            assert_eq!(f.len(), head + 4 + n, "{n}");
            let (fin, op, payload, used) = parse(&f).unwrap().unwrap();
            assert!(fin);
            assert_eq!(op, OP_TEXT);
            assert_eq!(payload, vec![b'a'; n]);
            assert_eq!(used, f.len());
        }
    }

    #[test]
    fn messages_come_whole_however_they_arrive() {
        let mut input = OK.to_vec();
        input.extend(server(true, OP_TEXT, br#"{"id":1}"#));
        // Fragmented, with a ping between the fragments.
        input.extend(server(false, OP_TEXT, b"{\"a\":"));
        input.extend(server(true, OP_PING, b"hi"));
        input.extend(server(true, OP_CONT, b"2}"));
        input.extend(server(true, OP_TEXT, &vec![b'x'; 70_000]));
        // A byte at a time, so every frame arrives in pieces.
        let mut c = Conn::open(Pipe::new(input, 1), [0; 16]).unwrap();
        let mut got = Vec::new();
        while let Some(m) = c.recv([9, 9, 9, 9]).unwrap() {
            got.push(m);
        }
        assert_eq!(got.len(), 3);
        assert_eq!(got[0], r#"{"id":1}"#);
        assert_eq!(got[1], r#"{"a":2}"#);
        assert_eq!(got[2].len(), 70_000);
        // The ping was answered, masked.
        let written = &c.stream().written;
        let pong = frame(OP_PONG, b"hi", [9, 9, 9, 9]);
        assert!(find(written, &pong).is_some());
    }

    #[test]
    fn a_close_or_the_end_is_an_error_not_a_timeout() {
        let mut input = OK.to_vec();
        input.extend(server(true, OP_CLOSE, b""));
        let mut c = Conn::open(Pipe::new(input, 64), [0; 16]).unwrap();
        let e = c.recv([0; 4]).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::UnexpectedEof);
        assert!(c.recv([0; 4]).is_err());

        // A frame claiming more than yo takes.
        let mut input = OK.to_vec();
        input.extend([0x81, 127]);
        input.extend((u64::MAX).to_be_bytes());
        let mut c = Conn::open(Pipe::new(input, 64), [0; 16]).unwrap();
        assert_eq!(
            c.recv([0; 4]).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );

        // Not text.
        let mut input = OK.to_vec();
        input.extend(server(true, OP_TEXT, &[0xff, 0xfe]));
        let mut c = Conn::open(Pipe::new(input, 64), [0; 16]).unwrap();
        assert_eq!(
            c.recv([0; 4]).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
    }
}
