#![allow(dead_code)]

use std::collections::BTreeSet;
use std::io::Write;
use std::net::SocketAddr;
use std::num::{NonZeroU32, NonZeroU64};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

use bytes::{Buf, Bytes};
use http::{Method, StatusCode};
use knot_edge::{
    BodyInactivityTimeout, BurstSize, CertSource, EdgeConfig, EdgeGuards, HeaderTimeout,
    IdleTimeout, ListenLimits, MaxInflightRequests, RequestTimeout, RequestsPerSecond,
    RequiresFullHandshake, StaticCertPaths, TlsSetup, WriteRequestTimeout, ZeroRttRoutes,
};
use knot_git::Layout;
use knot_runtime::{K256Signer, OsEntropy, Signer};
use knot_secrets::{MasterKey, SealedStore};
use knot_types::{ActorId, Did, KnotId, ObjectFormat};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::aws_lc_rs;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

pub fn nz32(value: u32) -> NonZeroU32 {
    NonZeroU32::new(value).unwrap()
}

pub fn nz64(value: u64) -> NonZeroU64 {
    NonZeroU64::new(value).unwrap()
}

pub fn pkt(payload: &[u8]) -> Vec<u8> {
    assert!(
        payload.len() + 4 <= 0xFFF0,
        "pkt-line payload exceeds the 65516-byte maximum"
    );
    let mut out = format!("{:04x}", payload.len() + 4).into_bytes();
    out.extend_from_slice(payload);
    out
}

pub fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

pub fn write_self_signed(dir: &Path) -> (PathBuf, PathBuf, Vec<u8>) {
    let generated =
        rcgen::generate_simple_self_signed(vec!["localhost".to_string(), "127.0.0.1".to_string()])
            .unwrap();
    let cert_path = dir.join("cert.pem");
    let key_path = dir.join("key.pem");
    std::fs::write(&cert_path, generated.cert.pem()).unwrap();
    std::fs::write(&key_path, generated.signing_key.serialize_pem()).unwrap();
    let der = generated.cert.der().as_ref().to_vec();
    (cert_path, key_path, der)
}

pub fn edge_config(addr: SocketAddr, cert: PathBuf, key: PathBuf) -> EdgeConfig {
    EdgeConfig {
        http_addr: knot_edge::PublicBind::new(addr),
        limits: ListenLimits::new(
            HeaderTimeout::from_millis(nz64(30_000)),
            IdleTimeout::from_millis(nz64(120_000)),
            nz32(1024),
        ),
        guards: EdgeGuards::new(
            RequestsPerSecond::new(nz32(1_000_000)),
            BurstSize::new(nz32(1_000_000)),
            MaxInflightRequests::new(nz32(10_000)),
            RequestTimeout::from_millis(nz64(120_000)),
            BodyInactivityTimeout::from_millis(nz64(120_000)),
            WriteRequestTimeout::from_millis(nz64(1_800_000)),
            knot_types::ProxyTrust::default(),
        ),
        tls: Some(TlsSetup {
            source: CertSource::Static(StaticCertPaths {
                cert_path: knot_edge::CertChainPath::new(cert),
                key_path: knot_edge::PrivateKeyPath::new(key),
            }),
            http3: true,
            internal: None,
        }),
    }
}

pub struct Edge {
    pub addr: SocketAddr,
    pub shutdown: CancellationToken,
    pub task: JoinHandle<Result<(), knot_edge::EdgeError>>,
    pub client: quinn::Endpoint,
}

async fn probe_identity(
    endpoint: &quinn::Endpoint,
    addr: SocketAddr,
    expected_cert: &[u8],
) -> Option<bool> {
    let connecting = endpoint.connect(addr, "localhost").ok()?;
    let connection = tokio::time::timeout(Duration::from_millis(250), connecting)
        .await
        .ok()?
        .ok()?;
    let ours = connection
        .peer_identity()
        .and_then(|identity| identity.downcast::<Vec<CertificateDer<'static>>>().ok())
        .map(|certs| {
            certs
                .first()
                .is_some_and(|cert| cert.as_ref() == expected_cert)
        })
        .unwrap_or(false);
    connection.close(0u32.into(), b"probe done");
    Some(ours)
}

async fn await_ready(
    endpoint: &quinn::Endpoint,
    addr: SocketAddr,
    task: &mut JoinHandle<Result<(), knot_edge::EdgeError>>,
    expected_cert: &[u8],
) -> bool {
    for _ in 0..200 {
        if task.is_finished() {
            return false;
        }
        if let Some(ours) = probe_identity(endpoint, addr, expected_cert).await {
            return ours;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    false
}

pub async fn serve_edge(
    certdir: &Path,
    build: impl Fn() -> (RequiresFullHandshake, ZeroRttRoutes),
) -> Edge {
    for _ in 0..8 {
        let addr: SocketAddr = format!("127.0.0.1:{}", free_port()).parse().unwrap();
        let (cert, key, cert_der) = write_self_signed(certdir);
        let (app, advertisement) = build();
        let shutdown = CancellationToken::new();
        let mut task = tokio::spawn(knot_edge::serve(
            edge_config(addr, cert, key),
            app,
            advertisement,
            shutdown.clone(),
        ));
        let client = h3_client();
        if await_ready(&client, addr, &mut task, &cert_der).await {
            return Edge {
                addr,
                shutdown,
                task,
                client,
            };
        }
        client.close(0u32.into(), b"stand up retry");
        shutdown.cancel();
        let _ = task.await;
    }
    panic!("couldn't bind a free TCP+UDP port for the edge after several attempts");
}

#[derive(Debug)]
struct AcceptAnyServerCert;

impl ServerCertVerifier for AcceptAnyServerCert {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(
            message,
            cert,
            dss,
            &aws_lc_rs::default_provider().signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &aws_lc_rs::default_provider().signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        aws_lc_rs::default_provider()
            .signature_verification_algorithms
            .supported_schemes()
    }
}

pub fn h3_client() -> quinn::Endpoint {
    let mut crypto =
        rustls::ClientConfig::builder_with_provider(Arc::new(aws_lc_rs::default_provider()))
            .with_protocol_versions(&[&rustls::version::TLS13])
            .unwrap()
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(AcceptAnyServerCert))
            .with_no_client_auth();
    crypto.alpn_protocols = vec![b"h3".to_vec()];
    crypto.resumption = rustls::client::Resumption::disabled();
    let quic = quinn::crypto::rustls::QuicClientConfig::try_from(crypto).unwrap();
    let mut endpoint = quinn::Endpoint::client("127.0.0.1:0".parse().unwrap()).unwrap();
    endpoint.set_default_client_config(quinn::ClientConfig::new(Arc::new(quic)));
    endpoint
}

pub async fn drain(
    stream: &mut h3::client::RequestStream<h3_quinn::BidiStream<Bytes>, Bytes>,
) -> Vec<u8> {
    let mut out = Vec::new();
    while let Some(mut chunk) = stream.recv_data().await.unwrap() {
        out.extend_from_slice(&chunk.copy_to_bytes(chunk.remaining()));
    }
    out
}

pub async fn finish_request(
    stream: &mut h3::client::RequestStream<h3_quinn::BidiStream<Bytes>, Bytes>,
) {
    match stream.finish().await {
        Ok(()) => (),
        Err(h3::error::StreamError::RemoteTerminate { code, .. })
            if code == h3::error::Code::H3_NO_ERROR => {}
        Err(error) => panic!("finishing the request stream failed: {error}"),
    }
}

pub async fn h3_request(
    edge: &Edge,
    method: Method,
    uri: String,
    headers: &[(&str, &str)],
    body: Option<Bytes>,
    warmup: Option<&str>,
) -> (StatusCode, Vec<u8>) {
    let connection = edge
        .client
        .connect(edge.addr, "localhost")
        .unwrap()
        .await
        .unwrap();
    let quic = connection.clone();
    let (mut driver, mut sender) = h3::client::new(h3_quinn::Connection::new(connection))
        .await
        .unwrap();
    let drive = tokio::spawn(async move {
        let _ = std::future::poll_fn(|cx| driver.poll_close(cx)).await;
    });

    if let Some(warmup) = warmup {
        let request = http::Request::get(warmup).body(()).unwrap();
        let mut stream = sender.send_request(request).await.unwrap();
        finish_request(&mut stream).await;
        let _ = stream.recv_response().await.unwrap();
        drain(&mut stream).await;
    }

    let request = headers
        .iter()
        .fold(
            http::Request::builder().method(method).uri(uri),
            |builder, (name, value)| builder.header(*name, *value),
        )
        .body(())
        .unwrap();
    let mut stream = sender.send_request(request).await.unwrap();
    if let Some(body) = body {
        stream.send_data(body).await.unwrap();
    }
    finish_request(&mut stream).await;
    let status = stream.recv_response().await.unwrap().status();
    let out = drain(&mut stream).await;
    quic.close(0u32.into(), b"done");
    drive.abort();
    (status, out)
}

pub fn kill_delays(full: Duration) -> Vec<Duration> {
    let fractions = [0.20, 0.35, 0.45, 0.55, 0.65, 0.75, 0.85, 0.95];
    std::iter::once(Duration::from_millis(1))
        .chain(std::iter::once(Duration::from_millis(3)))
        .chain(fractions.iter().map(|fraction| full.mul_f64(*fraction)))
        .chain(std::iter::once(full.mul_f64(2.0)))
        .collect()
}

pub fn spawn_worker(test: &str, envs: &[(&str, &str)]) -> std::process::Child {
    let mut command = std::process::Command::new(std::env::current_exe().unwrap());
    command
        .args(["--exact", test, "--nocapture"])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    for (key, value) in envs {
        command.env(key, value);
    }
    command.spawn().expect("spawn chaos worker")
}

pub type H3Answer = (StatusCode, Vec<(String, String)>, Vec<u8>);

pub struct H3Session {
    sender: h3::client::SendRequest<h3_quinn::OpenStreams, Bytes>,
    quic: quinn::Connection,
    drive: JoinHandle<()>,
}

impl H3Session {
    async fn over(connection: quinn::Connection) -> Self {
        let quic = connection.clone();
        let (mut driver, sender) = h3::client::new(h3_quinn::Connection::new(connection))
            .await
            .unwrap();
        let drive = tokio::spawn(async move {
            let _ = std::future::poll_fn(|cx| driver.poll_close(cx)).await;
        });
        Self {
            sender,
            quic,
            drive,
        }
    }

    pub async fn full_handshake(edge: &Edge) -> Self {
        let connection = edge
            .client
            .connect(edge.addr, "localhost")
            .unwrap()
            .await
            .unwrap();
        Self::over(connection).await
    }

    pub async fn send(
        &mut self,
        method: Method,
        uri: &str,
        headers: &[(&str, &str)],
        body: Option<Bytes>,
    ) -> H3Answer {
        answer(self.start(method, uri, headers, body).await).await
    }

    pub async fn start(
        &mut self,
        method: Method,
        uri: &str,
        headers: &[(&str, &str)],
        body: Option<Bytes>,
    ) -> h3::client::RequestStream<h3_quinn::BidiStream<Bytes>, Bytes> {
        let request = headers
            .iter()
            .fold(
                http::Request::builder().method(method).uri(uri),
                |builder, (name, value)| builder.header(*name, *value),
            )
            .body(())
            .unwrap();
        let mut stream = self.sender.send_request(request).await.unwrap();
        if let Some(body) = body {
            stream.send_data(body).await.unwrap();
        }
        finish_request(&mut stream).await;
        stream
    }

    pub fn close(self) {
        self.quic.close(0u32.into(), b"done");
        self.drive.abort();
    }
}

pub async fn answer(
    mut stream: h3::client::RequestStream<h3_quinn::BidiStream<Bytes>, Bytes>,
) -> H3Answer {
    let response = stream.recv_response().await.unwrap();
    let status = response.status();
    let mut headers: Vec<(String, String)> = response
        .headers()
        .iter()
        .filter(|(name, _)| *name != http::header::DATE)
        .map(|(name, value)| (name.to_string(), value.to_str().unwrap().to_string()))
        .collect();
    headers.sort();
    (status, headers, drain(&mut stream).await)
}

// holds edge udp replies until `release()` because a localhost handshake would finish before 0-rtt goes out
pub struct HeldAnswers {
    addr: SocketAddr,
    release: Arc<tokio::sync::Notify>,
}

impl HeldAnswers {
    async fn between(edge: SocketAddr) -> Self {
        let near = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let far = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
        far.connect(edge).await.unwrap();
        let addr = near.local_addr().unwrap();
        let release = Arc::new(tokio::sync::Notify::new());
        let released = Arc::clone(&release);
        tokio::spawn(async move {
            let (mut up, mut down) = (vec![0u8; 65536], vec![0u8; 65536]);
            let mut client = None;
            let mut held = Some(Vec::new());
            loop {
                tokio::select! {
                    Ok((len, from)) = near.recv_from(&mut up) => {
                        client = Some(from);
                        let _ = far.send(&up[..len]).await;
                    }
                    Ok(len) = far.recv(&mut down) => match (&mut held, client) {
                        (Some(held), _) => held.push(down[..len].to_vec()),
                        (None, Some(client)) => {
                            let _ = near.send_to(&down[..len], client).await;
                        }
                        (None, None) => {}
                    },
                    () = released.notified(), if held.is_some() => {
                        for datagram in held.take().unwrap() {
                            let _ = near.send_to(&datagram, client.unwrap()).await;
                        }
                    }
                    else => {}
                }
            }
        });
        Self { addr, release }
    }

    pub fn release(&self) {
        self.release.notify_one();
    }
}

// rustls's memory cache never returns the tickets quinn stores in it
#[derive(Debug, Default)]
pub struct TicketStore {
    tickets: std::sync::Mutex<Vec<rustls::client::Tls13ClientSessionValue>>,
}

impl rustls::client::ClientSessionStore for TicketStore {
    fn set_kx_hint(&self, _: ServerName<'static>, _: rustls::NamedGroup) {}

    fn kx_hint(&self, _: &ServerName<'_>) -> Option<rustls::NamedGroup> {
        None
    }

    fn set_tls12_session(
        &self,
        _: ServerName<'static>,
        _: rustls::client::Tls12ClientSessionValue,
    ) {
    }

    fn tls12_session(&self, _: &ServerName<'_>) -> Option<rustls::client::Tls12ClientSessionValue> {
        None
    }

    fn remove_tls12_session(&self, _: &ServerName<'static>) {}

    fn insert_tls13_ticket(
        &self,
        _: ServerName<'static>,
        value: rustls::client::Tls13ClientSessionValue,
    ) {
        self.tickets.lock().unwrap().push(value);
    }

    fn take_tls13_ticket(
        &self,
        _: &ServerName<'static>,
    ) -> Option<rustls::client::Tls13ClientSessionValue> {
        self.tickets.lock().unwrap().pop()
    }
}

pub struct ZeroRttClient {
    endpoint: quinn::Endpoint,
}

impl ZeroRttClient {
    pub fn new() -> Self {
        let mut crypto =
            rustls::ClientConfig::builder_with_provider(Arc::new(aws_lc_rs::default_provider()))
                .with_protocol_versions(&[&rustls::version::TLS13])
                .unwrap()
                .dangerous()
                .with_custom_certificate_verifier(Arc::new(AcceptAnyServerCert))
                .with_no_client_auth();
        crypto.alpn_protocols = vec![b"h3".to_vec()];
        crypto.resumption = rustls::client::Resumption::store(Arc::new(TicketStore::default()));
        crypto.enable_early_data = true;
        let quic = quinn::crypto::rustls::QuicClientConfig::try_from(crypto).unwrap();
        let mut endpoint = quinn::Endpoint::client("127.0.0.1:0".parse().unwrap()).unwrap();
        endpoint.set_default_client_config(quinn::ClientConfig::new(Arc::new(quic)));
        Self { endpoint }
    }

    pub async fn learn_a_ticket(&self, edge: &Edge, uri: &str) {
        let connection = self
            .endpoint
            .connect(edge.addr, "localhost")
            .unwrap()
            .await
            .unwrap();
        let mut session = H3Session::over(connection).await;
        let (status, _, _) = session.send(Method::GET, uri, &[], None).await;
        assert!(status.is_success(), "the ticket connection is served");
        session.close();
    }

    // a connection that couldn't start early still gets a fresh ticket for the retry
    pub async fn resume(&self, edge: &Edge) -> (H3Session, quinn::ZeroRttAccepted, HeldAnswers) {
        for _ in 0..4 {
            let held = HeldAnswers::between(edge.addr).await;
            let connecting = self.endpoint.connect(held.addr, "localhost").unwrap();
            match connecting.into_0rtt() {
                Ok((connection, accepted)) => {
                    return (H3Session::over(connection).await, accepted, held);
                }
                Err(connecting) => {
                    held.release();
                    let connection = connecting.await.unwrap();
                    connection.close(0u32.into(), b"no ticket yet");
                }
            }
        }
        panic!("four connections in a row left no ticket that allows early data");
    }
}

pub const PINNED_DATE: &str = "2026-06-20T12:00:00+00:00";

pub fn git(cwd: &Path, args: &[&str]) -> String {
    let out = knot_fixtures::command_at(cwd, PINNED_DATE)
        .args(args)
        .output()
        .expect("git runs");
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().trim().to_string()
}

pub fn object_set(dir: &Path) -> BTreeSet<String> {
    git(
        dir,
        &[
            "cat-file",
            "--batch-all-objects",
            "--batch-check=%(objectname)",
        ],
    )
    .lines()
    .map(|line| line.trim().to_string())
    .filter(|line| !line.is_empty())
    .collect()
}

pub fn index_pack(repo: &Path, pack: &[u8]) {
    let mut child = knot_fixtures::command(repo)
        .args(["index-pack", "--stdin", "--fix-thin"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn index-pack");
    child.stdin.take().unwrap().write_all(pack).unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "index-pack failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

pub fn extract_pack(response: &[u8]) -> Vec<u8> {
    let mut channel = Vec::new();
    let mut pos = 0usize;
    while pos + 4 <= response.len() {
        let len = std::str::from_utf8(&response[pos..pos + 4])
            .ok()
            .and_then(|hex| usize::from_str_radix(hex, 16).ok())
            .unwrap_or(0);
        pos += 4;
        if len < 4 {
            continue;
        }
        let end = (pos + len - 4).min(response.len());
        let payload = &response[pos..end];
        pos = end;
        if payload.first() == Some(&1) {
            channel.extend_from_slice(&payload[1..]);
        }
    }
    match channel.windows(4).position(|window| window == b"PACK") {
        Some(start) => channel.split_off(start),
        None => channel,
    }
}

pub fn fetch_body(tip: &str) -> Bytes {
    let mut body = Vec::new();
    body.extend_from_slice(&pkt(b"command=fetch\n"));
    body.extend_from_slice(&pkt(b"agent=knot/0\n"));
    body.extend_from_slice(b"0001");
    body.extend_from_slice(&pkt(b"no-progress\n"));
    body.extend_from_slice(&pkt(b"ofs-delta\n"));
    body.extend_from_slice(&pkt(format!("want {tip}\n").as_bytes()));
    body.extend_from_slice(&pkt(b"done\n"));
    body.extend_from_slice(b"0000");
    Bytes::from(body)
}

pub fn did_document(signer: &K256Signer, did: &Did, pds: &str) -> Vec<u8> {
    let multikey = ActorId::new(knot_types::crypto::multikey(
        0xe7,
        signer.public_key().as_bytes(),
    ))
    .unwrap();
    serde_json::to_vec(&serde_json::json!({
        "id": did.as_str(),
        "alsoKnownAs": ["at://nel.pet"],
        "verificationMethod": [{
            "id": format!("{}#atproto", did.as_str()),
            "type": "Multikey",
            "controller": did.as_str(),
            "publicKeyMultibase": multikey.as_str()
        }],
        "service": [{
            "id": "#atproto_pds",
            "type": "AtprotoPersonalDataServer",
            "serviceEndpoint": pds
        }]
    }))
    .unwrap()
}

pub fn keygen(dir: &Path) -> (String, String) {
    let path = dir.join("client");
    let out = Command::new("ssh-keygen")
        .args([
            "-t",
            "ed25519",
            "-N",
            "",
            "-C",
            "nel@oyster.cafe",
            "-f",
            path.to_str().unwrap(),
        ])
        .output()
        .expect("ssh-keygen runs");
    assert!(out.status.success());
    let public_line = std::fs::read_to_string(dir.join("client.pub"))
        .unwrap()
        .trim()
        .to_string();
    (path.to_str().unwrap().to_string(), public_line)
}

pub fn bootstrap_target(root: &Path, knot: &KnotId, master: &MasterKey) -> (Layout, K256Signer) {
    let repos = root.join("repos");
    std::fs::create_dir_all(&repos).unwrap();
    let layout = Layout::new(&repos)
        .with_object_format(ObjectFormat::SHA1)
        .reserving_meta(knot)
        .unwrap();
    layout.bootstrap_meta(knot).unwrap();
    let secrets = SealedStore::open(root.join("sealed-keys"), master, Box::new(OsEntropy)).unwrap();
    secrets.ensure(knot).unwrap();
    let signer = secrets.signer(knot).unwrap();
    (layout, signer)
}
