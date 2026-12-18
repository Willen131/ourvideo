//! Authenticated loopback control. All application handlers run after mutual proof.
use crate::*;
use parking_lot::RwLock;
use serde_json::{Value, json};
use std::{
    borrow::Borrow,
    fs::{self, File},
    io::{self, BufRead, BufReader, Write},
    net::{Ipv4Addr, Shutdown, TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{
        Arc, Weak,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

pub type SharedEngine = Arc<RwLock<SyncEngine>>;
type Handler = dyn Fn(&ControlRequest) -> Result<Value> + Send + Sync + 'static;
const AUTH: Duration = Duration::from_secs(10);
const IDLE: Duration = Duration::from_secs(60);
const CLIENTS: usize = 16;
const AUTH_MSG: &str = "Authenticate via auth.challenge/auth.verify first";
fn protocol(s: impl Into<String>) -> OurVideoError {
    OurVideoError::Protocol(s.into())
}
fn string<'a>(p: &'a Value, key: &str) -> Result<&'a str> {
    p[key]
        .as_str()
        .ok_or_else(|| protocol(format!("expected string {key}")))
}
fn hex(s: &str, len: usize) -> bool {
    s.len() == len && s.bytes().all(|b| b.is_ascii_hexdigit())
}

#[cfg(windows)]
fn restrict_acl(path: &Path) -> Result<()> {
    use std::{os::windows::process::CommandExt, process::Command};
    let system = PathBuf::from(
        std::env::var_os("SystemRoot").ok_or_else(|| protocol("missing SystemRoot"))?,
    )
    .join("System32");
    let user = Command::new(system.join("whoami.exe"))
        .creation_flags(0x08000000)
        .args(["/user", "/fo", "csv", "/nh"])
        .output()?;
    let row = String::from_utf8_lossy(&user.stdout);
    let sid = row
        .trim()
        .rsplit(',')
        .next()
        .unwrap_or_default()
        .trim_matches('"');
    if !user.status.success()
        || !sid.starts_with("S-1-")
        || !sid[2..].bytes().all(|b| b.is_ascii_digit() || b == b'-')
    {
        return Err(protocol("cannot determine token owner"));
    }
    let result = Command::new(system.join("icacls.exe"))
        .creation_flags(0x08000000)
        .arg(path)
        .args(["/inheritance:r", "/grant:r", &format!("*{sid}:F")])
        .output()?;
    if !result.status.success() {
        return Err(protocol("cannot protect token ACL"));
    }
    Ok(())
}

fn publish(dir: &Path, port: u16, token: &str) -> Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let path = token_file_path(dir, port);
    let tmp = dir.join(format!(".{}.tmp", uuid::Uuid::new_v4()));
    let mut opts = File::options();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts.open(&tmp)?;
    let result = (|| -> Result<()> {
        #[cfg(windows)]
        restrict_acl(&tmp)?;
        file.write_all(token.as_bytes())?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, &path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result?;
    Ok(path)
}

pub struct ControlServer {
    port: u16,
    token_path: PathBuf,
    stop: Arc<AtomicBool>,
    listener: Option<JoinHandle<()>>,
}
impl ControlServer {
    pub fn start(
        port: u16,
        dir: &Path,
        engine: SharedEngine,
        mailbox: HotSwapMailbox,
    ) -> Result<Self> {
        Self::bind(port, dir, move |r| handle_control(&engine, &mailbox, r))
    }
    /// The desktop supplies render.preview, render.export and gui.state here.
    pub fn with_desktop<F>(
        port: u16,
        dir: &Path,
        engine: SharedEngine,
        mailbox: HotSwapMailbox,
        desktop: F,
    ) -> Result<Self>
    where
        F: Fn(&ControlRequest) -> Result<Value> + Send + Sync + 'static,
    {
        Self::bind(port, dir, move |r| match r.method.as_str() {
            "render.preview" | "render.export" | "gui.state" => desktop(r),
            _ => handle_control(&engine, &mailbox, r),
        })
    }
    pub fn bind<F>(port: u16, dir: &Path, handler: F) -> Result<Self>
    where
        F: Fn(&ControlRequest) -> Result<Value> + Send + Sync + 'static,
    {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        let token = Arc::new(generate_random_hex_token(32));
        let token_path = publish(dir, port, &token)?;
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let handler: Arc<Handler> = Arc::new(handler);
        let worker = thread::Builder::new()
            .name("ourvideo-control".into())
            .spawn(move || {
                let mut clients: Vec<(Weak<TcpStream>, JoinHandle<()>)> = Vec::new();
                while !flag.load(Ordering::Acquire) {
                    for i in (0..clients.len()).rev() {
                        if clients[i].1.is_finished() {
                            let _ = clients.swap_remove(i).1.join();
                        }
                    }
                    match listener.accept() {
                        Ok((stream, _)) => {
                            if clients.len() >= CLIENTS {
                                let _ = stream.shutdown(Shutdown::Both);
                                continue;
                            }
                            // Only the worker owns the socket. EOF and idle timeout close it
                            // immediately, even before the listener reaps the thread.
                            let stream = Arc::new(stream);
                            let socket = Arc::downgrade(&stream);
                            let h = handler.clone();
                            let key = token.clone();
                            let stopping = flag.clone();
                            let deadline = Instant::now() + AUTH;
                            if let Ok(join) = thread::Builder::new()
                                .name("ourvideo-peer".into())
                                .spawn(move || {
                                    if let Err(e) = serve(stream, &key, &*h, deadline, &stopping) {
                                        tracing::debug!(error = %e, "control connection closed");
                                    }
                                })
                            {
                                clients.push((socket, join));
                            }
                        }
                        Err(_) => thread::park_timeout(Duration::from_millis(5)),
                    }
                }
                drop(listener);
                for (stream, _) in &clients {
                    if let Some(stream) = stream.upgrade() {
                        let _ = stream.shutdown(Shutdown::Both);
                    }
                }
                for (_, join) in clients {
                    let _ = join.join();
                }
            });
        match worker {
            Ok(worker) => Ok(Self {
                port,
                token_path,
                stop,
                listener: Some(worker),
            }),
            Err(e) => {
                let _ = fs::remove_file(token_path);
                Err(e.into())
            }
        }
    }
    pub fn port(&self) -> u16 {
        self.port
    }
    pub fn shutdown(&mut self) {
        if let Some(worker) = self.listener.take() {
            self.stop.store(true, Ordering::Release);
            let _ = fs::remove_file(&self.token_path);
            worker.thread().unpark();
            let _ = worker.join();
        }
    }
}
impl Drop for ControlServer {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn read_line(
    socket: &mut BufReader<impl io::Read + Borrow<TcpStream>>,
    deadline: Instant,
    stop: Option<&AtomicBool>,
) -> io::Result<Vec<u8>> {
    let mut line = Vec::new();
    loop {
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .filter(|d| !d.is_zero())
            .ok_or(io::ErrorKind::TimedOut)?;
        if stop.is_some_and(|s| s.load(Ordering::Acquire)) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        // Winsock shutdown on a duplicate handle need not wake a blocked recv.
        let timeout = if stop.is_some() {
            remaining.min(Duration::from_millis(150))
        } else {
            remaining
        };
        socket.get_ref().borrow().set_read_timeout(Some(timeout))?;
        let chunk = match socket.fill_buf() {
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                ) =>
            {
                continue;
            }
            result => result?,
        };
        if chunk.is_empty() {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        let newline = chunk.iter().position(|b| *b == b'\n');
        let n = newline.unwrap_or(chunk.len());
        if line.len() + n > MAX_CONTROL_LINE_BYTES {
            return Err(io::ErrorKind::InvalidData.into());
        }
        line.extend_from_slice(&chunk[..n]);
        socket.consume(n + usize::from(newline.is_some()));
        if newline.is_some() {
            return Ok(line);
        }
    }
}
fn send(socket: &mut BufReader<impl Write>, value: &impl serde::Serialize) -> Result<()> {
    let mut bytes = serde_json::to_vec(value)?;
    if bytes.len() > MAX_CONTROL_LINE_BYTES {
        return Err(protocol("LINE_TOO_LARGE"));
    }
    bytes.push(b'\n');
    socket.get_mut().write_all(&bytes)?;
    Ok(())
}

fn serve(
    stream: Arc<TcpStream>,
    token: &str,
    handler: &Handler,
    deadline: Instant,
    stop: &AtomicBool,
) -> Result<()> {
    // Accepted sockets on Windows inherit the listener's nonblocking mode.
    stream.set_nonblocking(false)?;
    stream.set_write_timeout(Some(AUTH))?;
    stream.set_nodelay(true)?;
    let mut socket = BufReader::new(stream.as_ref());
    let mut challenge = None;
    let mut authenticated = false;
    loop {
        let line = match read_line(
            &mut socket,
            if authenticated {
                Instant::now() + IDLE
            } else {
                deadline
            },
            Some(stop),
        ) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == io::ErrorKind::InvalidData => {
                return send(
                    &mut socket,
                    &ControlResponse::err("", "LINE_TOO_LARGE", "Line exceeds 4 MiB"),
                );
            }
            Err(e) => return Err(e.into()),
        };
        let req: ControlRequest = match serde_json::from_slice(&line) {
            Ok(r) => r,
            Err(_) => {
                send(
                    &mut socket,
                    &ControlResponse::err("", "INVALID_REQUEST", "Expected JSON request"),
                )?;
                continue;
            }
        };
        let id = &req.id;
        let response = if !authenticated {
            match req.method.as_str() {
                "auth.challenge" => {
                    let client = string(&req.params, "clientNonce").unwrap_or_default();
                    if !hex(client, 32) {
                        return send(
                            &mut socket,
                            &ControlResponse::err(id, "UNAUTHORIZED", "Invalid client nonce"),
                        );
                    }
                    let server = generate_random_hex_token(16);
                    let proof = hmac_proof(token, "server", client, &server);
                    let result = json!({"serverNonce":server,"serverProof":proof});
                    challenge = Some((client.to_owned(), server));
                    ControlResponse::ok(id, result)
                }
                "auth.verify" => {
                    let proof = string(&req.params, "clientProof").unwrap_or_default();
                    if !challenge.take().is_some_and(|(client, server)| {
                        verify_hmac_proof(token, "client", &server, &client, proof)
                    }) {
                        return send(
                            &mut socket,
                            &ControlResponse::err(id, "UNAUTHORIZED", "Invalid client proof"),
                        );
                    }
                    authenticated = true;
                    socket.get_ref().set_write_timeout(Some(IDLE))?;
                    ControlResponse::ok(
                        id,
                        json!({"authenticated":true,"protocol":CONTROL_PROTOCOL_VERSION}),
                    )
                }
                _ => ControlResponse::err(id, "UNAUTHORIZED", AUTH_MSG),
            }
        } else {
            let outcome = match req.method.as_str() {
                "auth.verify" | "auth.challenge" => Err(protocol("Already authenticated")),
                "ping" => Ok(json!({"pong":true,"protocol":CONTROL_PROTOCOL_VERSION})),
                "render.preview"
                    if !req.params["frames"].as_array().is_some_and(|f| {
                        (1..=64).contains(&f.len()) && f.iter().all(Value::is_i64)
                    }) =>
                {
                    Err(protocol("expected 1..=64 integer frames"))
                }
                "render.export"
                    if !matches!(req.params["format"].as_str(), Some("mp4" | "png_seq"))
                        || !matches!(req.params["quality"].as_str(), Some("proxy" | "master")) =>
                {
                    Err(protocol("invalid export format or quality"))
                }
                _ => handler(&req),
            };
            match outcome {
                Ok(result) => ControlResponse::ok(id, result),
                Err(e) => {
                    let code = match &e {
                        OurVideoError::EpochConflict { .. } => "EPOCH_CONFLICT",
                        OurVideoError::HumanLocked { .. } => "HUMAN_LOCKED",
                        OurVideoError::Unauthorized(_) => "UNAUTHORIZED",
                        OurVideoError::NotFound(_) => "NOT_FOUND",
                        OurVideoError::Protocol(m) if m == "unknown method" => "METHOD_NOT_FOUND",
                        OurVideoError::Json(_)
                        | OurVideoError::Protocol(_)
                        | OurVideoError::InvalidScene(_) => "INVALID_PARAMS",
                        _ => "INTERNAL_ERROR",
                    };
                    ControlResponse::err(id, code, e.to_string())
                }
            }
        };
        if let Err(e) = send(&mut socket, &response) {
            if matches!(e, OurVideoError::Protocol(_)) {
                send(
                    &mut socket,
                    &ControlResponse::err(id, "LINE_TOO_LARGE", "Response exceeds 4 MiB"),
                )?;
            } else {
                return Err(e);
            }
        }
    }
}

/// The loopback token grants agent access. Human-origin edits are local engine calls.
pub fn handle_control(
    engine: &SharedEngine,
    mailbox: &HotSwapMailbox,
    req: &ControlRequest,
) -> Result<Value> {
    let p = &req.params;
    let comp = || string(p, "compId");
    let layer = || string(p, "layerId");
    let batch = || string(p, "batchId");
    let origin = || -> Result<CommandOrigin> {
        let origin: CommandOrigin = serde_json::from_value(p["origin"].clone())?;
        if origin != CommandOrigin::Agent {
            return Err(OurVideoError::Unauthorized("reserved origin".into()));
        }
        Ok(origin)
    };
    let result = match req.method.as_str() {
        "ping" => json!({"pong":true}),
        "state.snapshot" => {
            let s = engine.read().snapshot();
            json!({"mutationEpoch":s.mutation_epoch,"lastOrigin":s.last_origin,"scene":&*s})
        }
        "command.apply" => serde_json::to_value(
            engine
                .write()
                .apply_command(origin()?, serde_json::from_value(p["op"].clone())?)?,
        )?,
        "command.batch" => serde_json::to_value(
            engine
                .write()
                .apply_batch(origin()?, serde_json::from_value(p.clone())?)?,
        )?,
        "batch.rollback" => {
            let mut engine = engine.write();
            let id = batch()?;
            if engine.recover_batch(id)?.origin != CommandOrigin::Agent {
                return Err(OurVideoError::Unauthorized(
                    "cannot roll back local edits".into(),
                ));
            }
            serde_json::to_value(engine.rollback_batch(id)?)?
        }
        "batch.recover" => serde_json::to_value(engine.read().recover_batch(batch()?)?)?,
        "history.undo" | "history.redo" => {
            let mut engine = engine.write();
            let undo = req.method == "history.undo";
            let stack = if undo {
                &engine.history.undo
            } else {
                &engine.history.redo
            };
            if stack
                .back()
                .is_some_and(|entry| entry.after.last_origin != CommandOrigin::Agent)
            {
                return Err(OurVideoError::Unauthorized(
                    "cannot change local history".into(),
                ));
            }
            serde_json::to_value(if undo { engine.undo()? } else { engine.redo()? })?
        }
        "layer.hot_swap_media" => {
            let (cid, id) = (comp()?, layer()?);
            let media = serde_json::from_value(p.clone())?;
            engine.read().validate_hot_swap(cid, id, &media)?;
            mailbox.enqueue(cid, id, media)?;
            json!({"queued":true})
        }
        "curve.sample_human" => {
            serde_json::to_value(engine.read().sample_human_curves(comp()?, layer()?))?
        }
        "curve.generalize" => serde_json::to_value(engine.write().generalize_curve_to_unlocked(
            comp()?,
            string(p, "sourceLayerId")?,
            &serde_json::from_value::<Vec<String>>(p["targetLayerIds"].clone())?,
            &serde_json::from_value::<Vec<String>>(p["propertyPaths"].clone())?,
        )?)?,
        _ => return Err(protocol("unknown method")),
    };
    Ok(result)
}

pub struct ControlClient {
    socket: BufReader<TcpStream>,
    seq: u64,
}
impl ControlClient {
    pub fn connect(port: u16, dir: &Path) -> Result<Self> {
        let token = read_auth_token(dir, port)?;
        if !hex(&token, 64) {
            return Err(protocol("invalid auth token"));
        }
        let deadline = Instant::now() + AUTH;
        let socket = TcpStream::connect_timeout(&(Ipv4Addr::LOCALHOST, port).into(), AUTH)?;
        socket.set_write_timeout(Some(AUTH))?;
        socket.set_nodelay(true)?;
        let mut client = Self {
            socket: BufReader::new(socket),
            seq: 0,
        };
        let nonce = generate_random_hex_token(16);
        let res = client.exchange("auth.challenge", json!({"clientNonce":nonce}), deadline)?;
        let server = string(&res, "serverNonce")?;
        if !hex(server, 32)
            || !verify_hmac_proof(
                &token,
                "server",
                &nonce,
                server,
                string(&res, "serverProof")?,
            )
        {
            return Err(OurVideoError::Unauthorized("invalid server proof".into()));
        }
        let proof = hmac_proof(&token, "client", server, &nonce);
        let res = client.exchange("auth.verify", json!({"clientProof":proof}), deadline)?;
        if res["authenticated"] != true || res["protocol"] != CONTROL_PROTOCOL_VERSION {
            return Err(protocol("failed protocol negotiation"));
        }
        client.socket.get_ref().set_write_timeout(Some(IDLE))?;
        Ok(client)
    }
    pub fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        self.exchange(method, params, Instant::now() + IDLE)
    }
    fn exchange(&mut self, method: &str, params: Value, deadline: Instant) -> Result<Value> {
        self.seq += 1;
        let id = self.seq.to_string();
        send(
            &mut self.socket,
            &ControlRequest {
                id: id.clone(),
                method: method.into(),
                params,
            },
        )?;
        let res: ControlResponse =
            serde_json::from_slice(&read_line(&mut self.socket, deadline, None)?)?;
        if res.id != id {
            return Err(protocol("mismatched response id"));
        }
        if res.ok {
            return Ok(res.result.unwrap_or_default());
        }
        let error = res.error.ok_or_else(|| protocol("missing error"))?;
        if error.code == "UNAUTHORIZED" {
            return Err(OurVideoError::Unauthorized(error.message));
        }
        Err(protocol(format!("{}: {}", error.code, error.message)))
    }
}

#[test]
fn idle_peer_releases_socket_at_auth_deadline() {
    use std::io::Read;
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    client.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    let (peer, _) = listener.accept().unwrap();
    let result = serve(
        Arc::new(peer),
        "unused",
        &|_| unreachable!(),
        Instant::now() + Duration::from_millis(30),
        &AtomicBool::new(false),
    );
    assert!(matches!(result, Err(OurVideoError::Io(e)) if e.kind() == io::ErrorKind::TimedOut));
    assert_eq!(client.read(&mut [0]).unwrap(), 0);
}
