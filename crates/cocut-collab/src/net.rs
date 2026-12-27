//! The encrypted link between collaborators: a host that friends join directly (LAN, VPN, a
//! tunnel) or through a relay, with ChaCha20-Poly1305 frames keyed by the invite link.
//!
//! The network threads only move messages: everything they receive goes to an inbox that the UI
//! thread drains each frame ([`crate::Collab::pump`]), and the UI is woken to do so. Media file
//! chunks are the exception: they are written to the cache on the network thread, so big files
//! never stall the editor.

use crate::patch::Op;
use base64::Engine as _;
use chacha20poly1305::aead::{Aead, KeyInit, OsRng};
use chacha20poly1305::{ChaCha20Poly1305, Nonce};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::Duration;

pub const PROTOCOL: u32 = 5;
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const VERSION_ERROR: &str = concat!("Both editors need CoCut ", env!("CARGO_PKG_VERSION"), ". Update both apps. Reconnect or request a current invite.");

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct PeerInfo {
    pub name: String,
    /// Seconds on the active sequence.
    pub playhead: f64,
    /// Name of the active sequence.
    pub sequence: String,
    /// How many clips are selected.
    pub selected: usize,
    /// Last thing this person did.
    pub doing: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Msg {
    Hello {
        name: String,
        protocol: u32,
        #[serde(default)]
        version: String,
    },
    Welcome {
        #[serde(default)]
        version: String,
        doc: Value,
        seq: u64,
        slot: u32,
        you: String,
        peers: Vec<PeerInfo>,
        can_edit: bool,
    },
    /// Host → one guest: whether they may change the project.
    Access {
        can_edit: bool,
    },
    Denied {
        reason: String,
    },
    /// Guest → host: these ops, made on top of every commit the guest had seen.
    Propose {
        local: u64,
        ops: Vec<Op>,
        label: String,
    },
    /// Host → everyone: the next change, in order. `origin`/`local` let the author retire it.
    Commit {
        seq: u64,
        origin: String,
        local: u64,
        ops: Vec<Op>,
        label: String,
    },
    Snapshot {
        doc: Value,
        seq: u64,
    },
    Resync,
    Presence {
        info: PeerInfo,
    },
    Gone {
        name: String,
    },
    WantFile {
        path: String,
    },
    FileData {
        path: String,
        total: u64,
        offset: u64,
        b64: String,
    },
    FileReady {
        path: String,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct JoinLink {
    pub addr: String,
    /// Set for relay links: the room the host registered on the relay.
    pub room: Option<String>,
    /// 64 hex chars: the shared encryption key. Whoever holds the link can join; nobody else can read the traffic.
    pub token: String,
}

impl std::fmt::Display for JoinLink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "cocut://v{VERSION}/")?;
        match &self.room {
            Some(r) => write!(f, "{}/{}/{}", self.addr, r, self.token),
            None => write!(f, "{}/{}", self.addr, self.token),
        }
    }
}

impl JoinLink {
    pub fn parse(s: &str) -> Result<Self, String> {
        let r = s.trim().strip_prefix("cocut://").ok_or("link must start with cocut://")?;
        let (version, r) = r.split_once('/').ok_or("Incomplete invite link.")?;
        if version.strip_prefix('v') != Some(VERSION) {
            return Err(VERSION_ERROR.into());
        }
        let parts: Vec<&str> = r.trim_end_matches('/').split('/').collect();
        let (addr, room, token) = match parts.as_slice() {
            [a, t] => (*a, None, *t),
            [a, room, t] => (*a, Some(room.to_string()), *t),
            _ => return Err("link is incomplete".into()),
        };
        if addr.is_empty() || token.len() != 64 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("link is incomplete or damaged".into());
        }
        Ok(Self { addr: addr.into(), room, token: token.to_ascii_lowercase() })
    }
}

/// What the network hands the UI thread.
#[derive(Debug)]
pub enum Inbound {
    /// A message from connection `conn` (guests: always 0, the host).
    Msg(u64, Msg),
    /// A file finished arriving: its shared path and where it is on this machine.
    FileArrived {
        shared: String,
        local: PathBuf,
    },
    /// The connection to the host closed (guests) or a guest left (host: with its name).
    Closed(u64, Option<String>),
    Error(String),
}

pub fn local_ip() -> String {
    // Connecting a UDP socket sends nothing; it only picks the outgoing interface.
    UdpSocket::bind("0.0.0.0:0")
        .and_then(|s| s.connect("8.8.8.8:80").map(|_| s))
        .and_then(|s| s.local_addr())
        .map(|a| a.ip().to_string())
        .unwrap_or_else(|_| "127.0.0.1".into())
}

pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn read_line_raw(s: &mut TcpStream) -> std::io::Result<String> {
    let mut out = Vec::new();
    let mut b = [0u8; 1];
    while out.len() < 256 {
        if s.read(&mut b)? == 0 || b[0] == b'\n' {
            break;
        }
        out.push(b[0]);
    }
    Ok(String::from_utf8_lossy(&out).to_string())
}

fn key_from_token(token: &str) -> Result<[u8; 32], String> {
    let bytes: Result<Vec<u8>, _> = (0..32).map(|i| u8::from_str_radix(token.get(i * 2..i * 2 + 2).unwrap_or("zz"), 16)).collect();
    let bytes = bytes.map_err(|_| "bad key in link".to_string())?;
    bytes.try_into().map_err(|_| "bad key in link".to_string())
}

// A saved invite can span restarts and simultaneous guests. Derive a new traffic key
// for every connection before the per-direction frame counters restart at zero.
fn session_cipher(stream: &mut TcpStream, reader: &mut BufReader<TcpStream>, key: &[u8; 32], hosting: bool) -> std::io::Result<ChaCha20Poly1305> {
    stream.set_read_timeout(Some(Duration::from_secs(40)))?;
    let mut salt = [0u8; 64];
    let (host, guest) = salt.split_at_mut(32);
    let (ours, theirs) = if hosting { (host, guest) } else { (guest, host) };
    ours.copy_from_slice(&ChaCha20Poly1305::generate_key(&mut OsRng));
    stream.write_all(ours)?;
    reader.read_exact(theirs)?;
    stream.set_read_timeout(None)?;
    Ok(ChaCha20Poly1305::new(blake3::keyed_hash(key, &salt).as_bytes().into()))
}

fn nonce(dir: u8, ctr: u64) -> Nonce {
    let mut n = [0u8; 12];
    n[0] = dir;
    n[4..].copy_from_slice(&ctr.to_be_bytes());
    Nonce::from(n)
}

const MAX_FRAME: usize = 512 << 20;

/// Frames are `u32 length` + AEAD ciphertext. `dir` is 0 for guest->host and 1 for host->guest.
fn write_frame(w: &mut impl Write, c: &ChaCha20Poly1305, dir: u8, ctr: &mut u64, m: &Msg) -> std::io::Result<()> {
    let plain = serde_json::to_vec(m).map_err(std::io::Error::other)?;
    let ct = c.encrypt(&nonce(dir, *ctr), plain.as_slice()).map_err(|_| std::io::Error::other("encrypt"))?;
    *ctr += 1;
    w.write_all(&(ct.len() as u32).to_be_bytes())?;
    w.write_all(&ct)
}

fn read_frame(r: &mut impl Read, c: &ChaCha20Poly1305, dir: u8, ctr: &mut u64) -> std::io::Result<Msg> {
    let mut len = [0u8; 4];
    r.read_exact(&mut len)?;
    let n = u32::from_be_bytes(len) as usize;
    if n > MAX_FRAME {
        return Err(std::io::Error::other("frame too large"));
    }
    let mut buf = vec![0u8; n];
    r.read_exact(&mut buf)?;
    let plain = c.decrypt(&nonce(dir, *ctr), buf.as_slice()).map_err(|_| std::io::Error::other("bad key or tampered data"))?;
    *ctr += 1;
    serde_json::from_slice(&plain).map_err(std::io::Error::other)
}

/// Outbound queue with a depth counter, so bulk file transfers can pace themselves.
#[derive(Clone)]
pub struct Out {
    tx: Sender<Msg>,
    pending: Arc<AtomicUsize>,
}

impl Out {
    pub fn send(&self, m: Msg) {
        self.pending.fetch_add(1, Ordering::SeqCst);
        let _ = self.tx.send(m);
    }
    /// Wait until the connection has drained, so bulk data never starves edits.
    fn wait_room(&self) -> bool {
        loop {
            let n = self.pending.load(Ordering::SeqCst);
            if n >= usize::MAX / 4 {
                return false;
            }
            if n <= 24 {
                return true;
            }
            thread::sleep(Duration::from_millis(2));
        }
    }
}

fn spawn_writer(mut stream: TcpStream, cipher: ChaCha20Poly1305, dir: u8) -> Out {
    let (tx, rx) = channel::<Msg>();
    let pending = Arc::new(AtomicUsize::new(0));
    let p2 = pending.clone();
    thread::spawn(move || {
        let mut ctr = 0u64;
        for m in rx {
            let r = write_frame(&mut stream, &cipher, dir, &mut ctr, &m);
            p2.fetch_sub(1, Ordering::SeqCst);
            if r.is_err() {
                p2.store(usize::MAX / 2, Ordering::SeqCst);
                break;
            }
        }
        let _ = stream.shutdown(std::net::Shutdown::Both);
    });
    Out { tx, pending }
}

pub type Wake = Arc<dyn Fn() + Send + Sync>;

struct Inner {
    is_host: bool,
    wake: Wake,
    inbox: Mutex<Vec<Inbound>>,
    /// Host: connection id → (name, queue). Guest: the host as connection 0.
    conns: Mutex<BTreeMap<u64, (String, Out)>>,
    key: String,
    link: Mutex<Option<JoinLink>>,
    relay_link: Mutex<Option<JoinLink>>,
    cache_dir: PathBuf,
    /// Files being received: shared path → (file, received, total).
    recv: Mutex<BTreeMap<String, (File, u64, u64)>>,
    stopped: std::sync::atomic::AtomicBool,
}

/// One side of a shared session.
#[derive(Clone)]
pub struct Net {
    inner: Arc<Inner>,
}

pub fn default_cache_dir() -> PathBuf {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    home.join(".cocut").join("media")
}

/// Where a collaborator's file is kept on this machine.
pub fn cache_path(dir: &std::path::Path, shared: &str) -> PathBuf {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    shared.hash(&mut h);
    let name = shared.rsplit(['/', '\\']).next().unwrap_or("media");
    let safe: String = name.chars().map(|c| if c.is_alphanumeric() || matches!(c, '.' | '-' | '_') { c } else { '_' }).collect();
    dir.join(format!("{:016x}", h.finish())).join(if safe.is_empty() { "media".into() } else { safe })
}

impl Net {
    fn new(is_host: bool, key: String, wake: Wake) -> Self {
        Self {
            inner: Arc::new(Inner {
                is_host,
                wake,
                inbox: Mutex::new(Vec::new()),
                conns: Mutex::new(BTreeMap::new()),
                key,
                link: Mutex::new(None),
                relay_link: Mutex::new(None),
                cache_dir: default_cache_dir(),
                recv: Mutex::new(BTreeMap::new()),
                stopped: Default::default(),
            }),
        }
    }

    fn push(&self, m: Inbound) {
        lock(&self.inner.inbox).push(m);
        (self.inner.wake)();
    }

    pub fn drain(&self) -> Vec<Inbound> {
        std::mem::take(&mut *lock(&self.inner.inbox))
    }

    pub fn is_host(&self) -> bool {
        self.inner.is_host
    }
    pub fn cache_dir(&self) -> &std::path::Path {
        &self.inner.cache_dir
    }
    pub fn stopped(&self) -> bool {
        self.inner.stopped.load(Ordering::SeqCst)
    }

    /// Host a session: listen for friends (LAN / VPN / tunnel). `public_host` overrides the
    /// advertised address.
    pub fn host(wake: Wake) -> Self {
        let key: String = ChaCha20Poly1305::generate_key(&mut OsRng).iter().map(|b| format!("{b:02x}")).collect();
        Self::new(true, key, wake)
    }

    pub(crate) fn for_room(wake: Wake, key: &iroh::SecretKey) -> Self {
        let token = blake3::derive_key("CoCut saved project invite v1", &key.to_bytes());
        Self::new(true, token.iter().map(|b| format!("{b:02x}")).collect(), wake)
    }

    pub fn listen(&self, public_host: Option<&str>, port: u16) -> Result<JoinLink, String> {
        if let Some(l) = lock(&self.inner.link).clone() {
            return Ok(l);
        }
        let cipher = key_from_token(&self.inner.key)?;
        // a loopback host is not exposed to the network (and Windows does not ask about the firewall)
        let bind = if public_host == Some("127.0.0.1") { "127.0.0.1" } else { "0.0.0.0" };
        let listener = TcpListener::bind((bind, port)).or_else(|_| TcpListener::bind((bind, 0))).map_err(|e| format!("cannot open a port: {e}"))?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        let host = public_host.map(str::trim).filter(|h| !h.is_empty()).map(str::to_string).unwrap_or_else(local_ip);
        let link = JoinLink { addr: format!("{host}:{port}"), room: None, token: self.inner.key.clone() };
        *lock(&self.inner.link) = Some(link.clone());
        let this = self.clone();
        thread::spawn(move || {
            let mut next = 0u64;
            for stream in listener.incoming().flatten() {
                if this.stopped() {
                    break;
                }
                next += 1;
                let (s, c, id) = (this.clone(), cipher.clone(), next);
                thread::spawn(move || {
                    if let Ok(rd) = stream.try_clone() {
                        s.serve_guest(stream, BufReader::new(rd), c, id);
                    }
                });
            }
        });
        Ok(link)
    }

    /// Open the session to the internet through a relay. Outbound only: no port forwarding needed.
    pub fn share_relay(&self, relay: &str) -> Result<JoinLink, String> {
        if let Some(l) = lock(&self.inner.relay_link).clone() {
            return Ok(l);
        }
        let cipher = key_from_token(&self.inner.key)?;
        let room: String = ChaCha20Poly1305::generate_key(&mut OsRng).iter().take(6).map(|b| format!("{b:02x}")).collect();
        let relay = relay.trim().trim_start_matches("cocut-relay://").trim_end_matches('/').to_string();
        let ctl = relay_register(&relay, &room)?;
        let link = JoinLink { addr: relay.clone(), room: Some(room.clone()), token: self.inner.key.clone() };
        *lock(&self.inner.relay_link) = Some(link.clone());
        let this = self.clone();
        thread::spawn(move || {
            let mut ctl = Some(ctl);
            let mut next = 1_000_000u64;
            while !this.stopped() {
                let c = match ctl.take() {
                    Some(c) => c,
                    None => match relay_register(&relay, &room) {
                        Ok(c) => c,
                        Err(_) => {
                            thread::sleep(Duration::from_secs(3));
                            continue;
                        }
                    },
                };
                for line in BufReader::new(c).split(b'\n').map_while(Result::ok) {
                    let line = String::from_utf8_lossy(&line).to_string();
                    if let Some(id) = line.strip_prefix("NEW ") {
                        next += 1;
                        let (s, cph, relay, pid, cid) = (this.clone(), cipher.clone(), relay.clone(), id.trim().to_string(), next);
                        thread::spawn(move || {
                            let Ok(mut st) = TcpStream::connect(&relay) else { return };
                            if writeln!(st, "ACCEPT {pid}").is_err() {
                                return;
                            }
                            let Ok(rd) = st.try_clone() else { return };
                            let mut rd = BufReader::new(rd);
                            let mut ok = String::new();
                            let _ = rd.read_line(&mut ok);
                            if ok.trim() == "OK" {
                                s.serve_guest(st, rd, cph, cid);
                            }
                        });
                    }
                }
                thread::sleep(Duration::from_secs(2));
            }
        });
        Ok(link)
    }

    pub fn link(&self) -> Option<JoinLink> {
        lock(&self.inner.link).clone()
    }
    pub fn relay_link(&self) -> Option<JoinLink> {
        lock(&self.inner.relay_link).clone()
    }

    fn serve_guest(&self, mut stream: TcpStream, mut reader: BufReader<TcpStream>, key: [u8; 32], id: u64) {
        let Ok(cipher) = session_cipher(&mut stream, &mut reader, &key, true) else { return };
        stream.set_nodelay(true).ok();
        let mut rctr = 0u64;
        // A wrong key fails to decrypt: drop silently, reveal nothing.
        let hello = match read_frame(&mut reader, &cipher, 0, &mut rctr) {
            Ok(Msg::Hello { protocol, ref version, .. }) if protocol != PROTOCOL || version != VERSION => {
                let out = spawn_writer(stream, cipher, 1);
                out.send(Msg::Denied { reason: VERSION_ERROR.into() });
                return;
            }
            Ok(m @ Msg::Hello { .. }) => m,
            _ => return,
        };
        let out = spawn_writer(stream, cipher.clone(), 1);
        lock(&self.inner.conns).insert(id, (String::new(), out.clone()));
        self.push(Inbound::Msg(id, hello));
        while let Ok(m) = read_frame(&mut reader, &cipher, 0, &mut rctr) {
            match m {
                Msg::FileData { path, total, offset, b64 } => self.recv_chunk(&path, total, offset, &b64),
                m => self.push(Inbound::Msg(id, m)),
            }
        }
        let name = lock(&self.inner.conns).remove(&id).map(|c| c.0);
        self.push(Inbound::Closed(id, name));
    }

    /// Host: close a connection once what is queued for it has been sent.
    pub fn drop_conn(&self, id: u64) {
        lock(&self.inner.conns).remove(&id);
    }

    /// Host: name a connection once its Hello has been answered.
    pub fn name_conn(&self, id: u64, name: &str) {
        if let Some(c) = lock(&self.inner.conns).get_mut(&id) {
            c.0 = name.to_string();
        }
    }

    pub fn conn_named(&self, name: &str) -> Option<u64> {
        lock(&self.inner.conns).iter().find(|(_, (n, _))| n == name).map(|(id, _)| *id)
    }

    /// Join a friend's session. Connects on a background thread; the Welcome (or an error)
    /// arrives through the inbox.
    pub fn join(link: &JoinLink, me: &str, wake: Wake) -> Self {
        let net = Self::new(false, link.token.clone(), wake);
        *lock(&net.inner.link) = Some(link.clone());
        let (this, link, me) = (net.clone(), link.clone(), me.to_string());
        thread::spawn(move || {
            if let Err(e) = this.connect(&link, &me) {
                this.push(Inbound::Error(e));
                this.push(Inbound::Closed(0, None));
            }
        });
        net
    }

    fn connect(&self, link: &JoinLink, me: &str) -> Result<(), String> {
        let cipher = key_from_token(&link.token)?;
        let addr: SocketAddr = {
            use std::net::ToSocketAddrs;
            link.addr.to_socket_addrs().map_err(|e| format!("bad address: {e}"))?.next().ok_or("bad address")?
        };
        let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(8)).map_err(|e| format!("cannot reach the host at {}: {e}", link.addr))?;
        stream.set_nodelay(true).ok();
        let mut reader = BufReader::new(stream.try_clone().map_err(|e| e.to_string())?);
        if let Some(room) = &link.room {
            writeln!(stream, "JOIN {room}").map_err(|e| e.to_string())?;
            let mut line = String::new();
            reader.read_line(&mut line).map_err(|e| e.to_string())?;
            if line.trim() != "OK" {
                return Err(format!("relay: {}", if line.trim().is_empty() { "no answer (is the host online?)" } else { line.trim() }));
            }
        }
        let cipher = session_cipher(&mut stream, &mut reader, &cipher, false)
            .map_err(|_| "Ask your friend to resume sharing this project and check both app versions.".to_string())?;
        let out = spawn_writer(stream, cipher.clone(), 0);
        out.send(Msg::Hello { name: me.into(), protocol: PROTOCOL, version: VERSION.into() });
        lock(&self.inner.conns).insert(0, ("host".into(), out));
        let mut rctr = 0u64;
        let mut first = true;
        loop {
            match read_frame(&mut reader, &cipher, 1, &mut rctr) {
                Ok(Msg::FileData { path, total, offset, b64 }) => self.recv_chunk(&path, total, offset, &b64),
                Ok(m) => {
                    first = false;
                    self.push(Inbound::Msg(0, m));
                }
                Err(_) if first => return Err("the host closed the connection (wrong or outdated link?)".into()),
                Err(_) => break,
            }
        }
        lock(&self.inner.conns).remove(&0);
        self.push(Inbound::Closed(0, None));
        Ok(())
    }

    pub fn send(&self, conn: u64, m: Msg) {
        if let Some((_, out)) = lock(&self.inner.conns).get(&conn) {
            out.send(m);
        }
    }

    pub fn broadcast(&self, m: &Msg, except: Option<u64>) {
        for (id, (name, out)) in lock(&self.inner.conns).iter() {
            // a guest that has not been welcomed yet gets nothing before its Welcome
            if Some(*id) != except && !name.is_empty() {
                out.send(m.clone());
            }
        }
    }

    pub fn peer_count(&self) -> usize {
        lock(&self.inner.conns).values().filter(|(n, _)| !n.is_empty()).count()
    }

    /// Stream a file to a connection in paced chunks, on its own thread.
    pub fn serve_file(&self, conn: u64, shared: String, src: PathBuf) {
        let Some(out) = lock(&self.inner.conns).get(&conn).map(|c| c.1.clone()) else { return };
        thread::spawn(move || {
            let Ok(mut f) = File::open(&src) else { return };
            let total = f.metadata().map(|m| m.len()).unwrap_or(0);
            let mut buf = vec![0u8; 256 * 1024];
            let mut offset = 0u64;
            loop {
                let Ok(n) = f.read(&mut buf) else { return };
                if !out.wait_room() {
                    return;
                }
                let b64 = base64::engine::general_purpose::STANDARD.encode(&buf[..n]);
                out.send(Msg::FileData { path: shared.clone(), total, offset, b64 });
                offset += n as u64;
                if n == 0 || offset >= total {
                    break;
                }
            }
        });
    }

    fn recv_chunk(&self, shared: &str, total: u64, offset: u64, b64: &str) {
        let Ok(data) = base64::engine::general_purpose::STANDARD.decode(b64) else { return };
        let dest = cache_path(&self.inner.cache_dir, shared);
        let part = dest.with_extension("part");
        let mut recv = lock(&self.inner.recv);
        if offset == 0 {
            if let Some(dir) = dest.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            match File::create(&part) {
                Ok(f) => {
                    recv.insert(shared.to_string(), (f, 0, total));
                }
                Err(e) => {
                    drop(recv);
                    self.push(Inbound::Error(format!("cannot save {shared}: {e}")));
                    return;
                }
            }
        }
        let Some((f, got, _)) = recv.get_mut(shared) else { return };
        if f.write_all(&data).is_err() {
            recv.remove(shared);
            return;
        }
        *got += data.len() as u64;
        if *got >= total {
            recv.remove(shared);
            drop(recv);
            let _ = std::fs::remove_file(&dest);
            if std::fs::rename(&part, &dest).is_ok() {
                self.push(Inbound::FileArrived { shared: shared.to_string(), local: dest });
            }
        } else {
            drop(recv);
            (self.inner.wake)();
        }
    }

    /// (shared path, received, total) for files still arriving.
    pub fn transfers(&self) -> Vec<(String, u64, u64)> {
        lock(&self.inner.recv).iter().map(|(p, (_, got, total))| (p.clone(), *got, *total)).collect()
    }

    /// Close every connection.
    pub fn stop(&self) {
        self.inner.stopped.store(true, Ordering::SeqCst);
        lock(&self.inner.conns).clear();
        // unblock the accept loop
        if let Some(l) = self.link()
            && self.inner.is_host
            && let Some(port) = l.addr.rsplit(':').next()
        {
            let _ = TcpStream::connect_timeout(&SocketAddr::from(([127, 0, 0, 1], port.parse().unwrap_or(0))), Duration::from_millis(200));
        }
    }
}

fn relay_register(relay: &str, room: &str) -> Result<TcpStream, String> {
    use std::net::ToSocketAddrs;
    let addr = relay.to_socket_addrs().map_err(|e| format!("bad relay address: {e}"))?.next().ok_or("bad relay address")?;
    let mut s = TcpStream::connect_timeout(&addr, Duration::from_secs(6)).map_err(|e| format!("cannot reach relay {relay}: {e}"))?;
    writeln!(s, "HOST {room}").map_err(|e| e.to_string())?;
    let line = read_line_raw(&mut s).map_err(|e| e.to_string())?;
    if line.trim() != "OK" {
        return Err(format!("relay refused: {}", line.trim()));
    }
    Ok(s)
}
