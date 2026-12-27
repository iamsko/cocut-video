//! CoCut relay: lets a host behind a router share a session with friends anywhere.
//!
//! The host dials OUT to the relay and registers a room; guests dial the relay with the room name;
//! the relay pairs the two sockets and copies bytes. Everything after pairing is end-to-end
//! encrypted by CoCut with the key in the invite link, so the relay only sees ciphertext.
//!
//! Run: `cocut-relay [port]` (default 7878, or $PORT). Put it on any machine with a public address.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

const MAX_ROOMS: usize = 5000;
const MAX_PENDING: usize = 2000;

#[derive(Default)]
struct State {
    rooms: HashMap<String, TcpStream>,
    pending: HashMap<u64, TcpStream>,
}

fn read_line(s: &mut TcpStream) -> Option<String> {
    let mut out = Vec::new();
    let mut b = [0u8; 1];
    while out.len() < 128 {
        match s.read(&mut b) {
            Ok(1) if b[0] == b'\n' => return Some(String::from_utf8_lossy(&out).trim().to_string()),
            Ok(1) => out.push(b[0]),
            _ => return None,
        }
    }
    None
}

fn valid_room(r: &str) -> bool {
    (6..=32).contains(&r.len()) && r.bytes().all(|b| b.is_ascii_alphanumeric())
}

fn main() {
    let port = std::env::args().nth(1).or_else(|| std::env::var("PORT").ok()).unwrap_or_else(|| "7878".into());
    let listener = TcpListener::bind(format!("0.0.0.0:{port}")).unwrap_or_else(|e| {
        eprintln!("cannot bind port {port}: {e}");
        std::process::exit(1);
    });
    eprintln!("cocut-relay listening on 0.0.0.0:{port}");
    let state = Arc::new(Mutex::new(State::default()));
    let next = Arc::new(AtomicU64::new(1));
    for conn in listener.incoming().flatten() {
        let (state, next) = (state.clone(), next.clone());
        thread::spawn(move || handle(conn, state, next));
    }
}

fn handle(mut conn: TcpStream, state: Arc<Mutex<State>>, next: Arc<AtomicU64>) {
    conn.set_nodelay(true).ok();
    conn.set_read_timeout(Some(Duration::from_secs(10))).ok();
    let Some(line) = read_line(&mut conn) else { return };
    let mut parts = line.split_whitespace();
    let (cmd, arg) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    match cmd {
        "HOST" => {
            if !valid_room(arg) {
                let _ = writeln!(conn, "ERR bad room");
                return;
            }
            {
                let mut st = state.lock().unwrap();
                if st.rooms.len() >= MAX_ROOMS || st.rooms.contains_key(arg) {
                    drop(st);
                    let _ = writeln!(conn, "ERR room unavailable");
                    return;
                }
                let Ok(ctl) = conn.try_clone() else { return };
                st.rooms.insert(arg.to_string(), ctl);
            }
            let _ = writeln!(conn, "OK");
            conn.set_read_timeout(None).ok();
            // Keep NAT mappings alive and notice a dead host.
            let (st2, room, mut pinger) = (state.clone(), arg.to_string(), conn.try_clone().unwrap());
            let alive = Arc::new(Mutex::new(true));
            let a2 = alive.clone();
            thread::spawn(move || {
                while *a2.lock().unwrap() {
                    thread::sleep(Duration::from_secs(20));
                    if pinger.write_all(b"PING\n").is_err() {
                        break;
                    }
                }
            });
            // Block until the host disconnects.
            let mut sink = [0u8; 64];
            while matches!(conn.read(&mut sink), Ok(n) if n > 0) {}
            *alive.lock().unwrap() = false;
            let mut st = st2.lock().unwrap();
            // Only remove our own registration.
            st.rooms.remove(&room);
        }
        "JOIN" => {
            let id = next.fetch_add(1, Ordering::SeqCst);
            let ctl = {
                let mut st = state.lock().unwrap();
                if st.pending.len() >= MAX_PENDING {
                    drop(st);
                    let _ = writeln!(conn, "ERR busy");
                    return;
                }
                let Some(ctl) = st.rooms.get(arg).and_then(|c| c.try_clone().ok()) else {
                    drop(st);
                    let _ = writeln!(conn, "ERR no such room (is the host online?)");
                    return;
                };
                let Ok(g) = conn.try_clone() else { return };
                st.pending.insert(id, g);
                ctl
            };
            let mut ctl = ctl;
            if writeln!(ctl, "NEW {id}").is_err() {
                state.lock().unwrap().pending.remove(&id);
                let _ = writeln!(conn, "ERR host unreachable");
                return;
            }
            // Give the host 15 seconds to answer, then drop the waiting guest.
            let st2 = state.clone();
            thread::spawn(move || {
                thread::sleep(Duration::from_secs(15));
                if let Some(g) = st2.lock().unwrap().pending.remove(&id) {
                    let _ = writeln!(&g, "ERR host did not answer");
                    let _ = g.shutdown(Shutdown::Both);
                }
            });
        }
        "ACCEPT" => {
            let Ok(id) = arg.parse::<u64>() else { return };
            let guest = state.lock().unwrap().pending.remove(&id);
            let Some(mut guest) = guest else {
                let _ = writeln!(conn, "ERR unknown or expired");
                return;
            };
            conn.set_read_timeout(None).ok();
            guest.set_read_timeout(None).ok();
            if writeln!(guest, "OK").is_err() || writeln!(conn, "OK").is_err() {
                return;
            }
            pipe(guest, conn);
        }
        _ => {
            let _ = writeln!(conn, "ERR unknown command");
        }
    }
}

fn pipe(a: TcpStream, b: TcpStream) {
    let (Ok(mut a_r), Ok(mut b_w)) = (a.try_clone(), b.try_clone()) else { return };
    let (a2, b2) = (a.try_clone().unwrap(), b.try_clone().unwrap());
    let t = thread::spawn(move || {
        let _ = std::io::copy(&mut a_r, &mut b_w);
        let _ = b2.shutdown(Shutdown::Both);
    });
    let (mut b_r, mut a_w) = (b, a);
    let _ = std::io::copy(&mut b_r, &mut a_w);
    let _ = a2.shutdown(Shutdown::Both);
    let _ = t.join();
}
