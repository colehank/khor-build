use super::*;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use tokio::io::{
    AsyncBufReadExt as _, AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _, BufReader,
};
use tokio::net::{TcpListener, TcpStream};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RelayFault {
    None,
    AllTraffic,
    PeerDatagrams,
    OutboundDatagrams,
}

#[derive(Default)]
struct RelayTraffic {
    frozen: AtomicBool,
    discarded_outbound: AtomicU64,
    discarded_inbound: AtomicU64,
    old_pongs: AtomicU64,
    old_reverse_datagrams: AtomicU64,
    fresh_datagrams: AtomicU64,
    upgrades: AtomicU64,
}

async fn forward(
    mut read: impl AsyncRead + Unpin,
    mut write: impl AsyncWrite + Unpin,
    traffic: &RelayTraffic,
    discarded: &AtomicU64,
) -> std::io::Result<()> {
    let mut buffer = [0; 8192];
    loop {
        let bytes = read.read(&mut buffer).await?;
        if bytes == 0 {
            return write.shutdown().await;
        }
        if traffic.frozen.load(Ordering::Acquire) {
            discarded.fetch_add(bytes as u64, Ordering::Relaxed);
        } else {
            write.write_all(&buffer[..bytes]).await?;
        }
    }
}

// The loopback relay uses one binary WebSocket frame per protocol message.
// Keep the HTTP handshake and relay ping/pong intact; drop only datagrams
// from sockets that already existed when the fault was activated.
async fn forward_relay_frames(
    read: impl AsyncRead + Unpin,
    mut write: impl AsyncWrite + Unpin,
    traffic: &RelayTraffic,
    old_socket: bool,
    fault: RelayFault,
) -> std::io::Result<()> {
    let mut read = BufReader::new(read);
    let mut line = Vec::new();
    let mut upgraded = false;
    loop {
        line.clear();
        if read.read_until(b'\n', &mut line).await? == 0 {
            return write.shutdown().await;
        }
        if line.starts_with(b"HTTP/1.1 101 ") {
            traffic.upgrades.fetch_add(1, Ordering::Relaxed);
            upgraded = true;
        }
        upgraded |= line.eq_ignore_ascii_case(b"Upgrade: websocket\r\n");
        write.write_all(&line).await?;
        if line == b"\r\n" {
            break;
        }
    }
    if !upgraded {
        tokio::io::copy(&mut read, &mut write).await?;
        return write.shutdown().await;
    }
    while let Some(first) = read.fill_buf().await?.first().copied() {
        read.consume(1);
        let second = read.read_u8().await?;
        let mut header = vec![first, second];
        let extended = match second & 0x7f {
            126 => 2,
            127 => 8,
            _ => 0,
        };
        let mut length = u64::from(second & 0x7f);
        if extended != 0 {
            length = 0;
            for _ in 0..extended {
                let byte = read.read_u8().await?;
                length = (length << 8) | u64::from(byte);
                header.push(byte);
            }
        }
        let mut mask = [0; 4];
        if second & 0x80 != 0 {
            read.read_exact(&mut mask).await?;
            header.extend(mask);
        }
        assert!(length <= 1024 * 1024, "unexpected loopback frame size");
        let mut payload = vec![0; length as usize];
        read.read_exact(&mut payload).await?;
        let kind = (first == 0x82)
            .then(|| payload.first().map(|byte| byte ^ mask[0]))
            .flatten();
        if traffic.frozen.load(Ordering::Acquire) {
            match (old_socket, kind) {
                (true, Some(4 | 5)) => {
                    traffic.discarded_outbound.fetch_add(1, Ordering::Relaxed);
                    continue;
                }
                (true, Some(6 | 7)) if fault == RelayFault::PeerDatagrams => {
                    traffic.discarded_inbound.fetch_add(1, Ordering::Relaxed);
                    continue;
                }
                (true, Some(6 | 7)) => {
                    traffic
                        .old_reverse_datagrams
                        .fetch_add(1, Ordering::Relaxed);
                }
                (true, Some(10)) => {
                    traffic.old_pongs.fetch_add(1, Ordering::Relaxed);
                }
                (false, Some(4..=7)) => {
                    traffic.fresh_datagrams.fetch_add(1, Ordering::Relaxed);
                }
                _ => {}
            }
        }
        write.write_all(&header).await?;
        write.write_all(&payload).await?;
    }
    write.shutdown().await
}

/// Keep the client's TCP sockets open while suppressing relay traffic on
/// that leg. A new QUIC connection using the same leg stalls as well.
async fn relay_gate(
    upstream: std::net::SocketAddr,
    fault: RelayFault,
) -> (String, Arc<RelayTraffic>, Aborts<()>) {
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let traffic = Arc::new(RelayTraffic::default());
    let traffic_for_proxy = traffic.clone();
    let proxy = tokio::spawn(async move {
        let mut connections = tokio::task::JoinSet::new();
        loop {
            tokio::select! {
                result = listener.accept() => {
                    let (client, _) = result.unwrap();
                    let traffic = traffic_for_proxy.clone();
                    let old_socket = !traffic.frozen.load(Ordering::Acquire);
                    connections.spawn(async move {
                        let relay = TcpStream::connect(upstream).await?;
                        let (client_read, client_write) = client.into_split();
                        let (relay_read, relay_write) = relay.into_split();
                        if fault != RelayFault::AllTraffic {
                            tokio::try_join!(
                                forward_relay_frames(client_read, relay_write, &traffic, old_socket, fault),
                                forward_relay_frames(relay_read, client_write, &traffic, old_socket, fault),
                            )?;
                        } else {
                            tokio::try_join!(
                                forward(client_read, relay_write, &traffic, &traffic.discarded_outbound),
                                forward(relay_read, client_write, &traffic, &traffic.discarded_inbound),
                            )?;
                        }
                        Ok::<_, std::io::Error>(())
                    });
                }
                _ = connections.join_next(), if !connections.is_empty() => {}
            }
        }
    });
    (url, traffic, Aborts(Some(proxy)))
}

fn relay_mode(url: &str) -> iroh::RelayMode {
    iroh::RelayMode::Custom(
        [Arc::new(iroh::RelayConfig::from(
            url.parse::<iroh::RelayUrl>().unwrap(),
        ))]
        .into_iter()
        .collect(),
    )
}

/// Verify the offered path from a separate client so the Node endpoint
/// under test has not already learned or validated its address.
async fn local_peer() -> iroh::Endpoint {
    iroh::Endpoint::builder(iroh::endpoint::presets::Minimal)
        .relay_mode(iroh::RelayMode::Disabled)
        .alpns(vec![ALPN.to_vec()])
        .clear_ip_transports()
        .bind_addr("127.0.0.1:0")
        .unwrap()
        .bind()
        .await
        .unwrap()
}

fn local_addrs(endpoint: &iroh::Endpoint) -> Vec<String> {
    endpoint
        .addr()
        .addrs
        .iter()
        .filter_map(|addr| match addr {
            iroh::TransportAddr::Ip(addr) => Some(addr.to_string()),
            _ => None,
        })
        .collect()
}

async fn accept(endpoint: &iroh::Endpoint) -> iroh::endpoint::Connection {
    endpoint
        .accept()
        .await
        .unwrap()
        .accept()
        .unwrap()
        .await
        .unwrap()
}

async fn prove_direct_path(server: &iroh::Endpoint) {
    let control = local_peer().await;
    let began = tokio::time::Instant::now();
    tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(
            async {
                let connection = control.connect(server.addr(), ALPN).await.unwrap();
                assert!(connection.paths().iter().any(|p| p.is_selected() && !p.is_relay()));
                let (mut send, mut recv) = connection.open_bi().await.unwrap();
                let request = Request::Ls { path: "/direct-control".into() };
                send.write_all(&proto::encode_request(&request).unwrap()).await.unwrap();
                send.finish().unwrap();
                let reply = recv.read_to_end(MAX_FRAME).await.unwrap();
                assert!(matches!(proto::decode::<Response>(&reply).unwrap(), Response::Dir { path, .. } if path == "/direct-control"));
                connection.close(0u32.into(), b"control complete");
            },
            async {
                let connection = accept(server).await;
                let (send, recv) = connection.accept_bi().await.unwrap();
                reply_to_directory(send, recv, Duration::ZERO).await;
                connection.closed().await;
            },
        );
    })
    .await
    .expect("the independent direct directory control must succeed");
    eprintln!("relay-no-ack direct control: elapsed={:?}", began.elapsed());
}

async fn reply_to_directory(
    mut send: iroh::endpoint::SendStream,
    mut recv: iroh::endpoint::RecvStream,
    delay: Duration,
) {
    let frame = recv.read_to_end(MAX_FRAME).await.unwrap();
    let Request::Ls { path } = proto::question(&frame).unwrap() else {
        panic!("expected a directory request");
    };
    tokio::time::sleep(delay).await;
    let response = proto::encode(&Response::Dir {
        path,
        entries: Vec::new(),
        truncated: false,
    })
    .unwrap();
    send.write_all(&response).await.unwrap();
    send.finish().unwrap();
}

#[derive(Clone, Copy, Debug)]
enum Workload {
    Directory,
    Session,
    File,
}

impl Workload {
    fn request(self) -> Request {
        match self {
            Self::Directory => Request::Ls {
                path: "/after-fault".into(),
            },
            Self::Session => Request::Open {
                kind: "shell".into(),
                title: "relay recovery".into(),
                cwd: String::new(),
                cmd: Vec::new(),
                cols: 80,
                rows: 24,
            },
            Self::File => Request::FetchPath {
                path: "/file".into(),
                offset: 0,
            },
        }
    }

    fn response(self, request: Request) -> Response {
        match (self, request) {
            (Self::Directory, Request::Ls { path }) => Response::Dir {
                path,
                entries: Vec::new(),
                truncated: false,
            },
            (Self::Session, Request::Open { title, .. }) => {
                assert_eq!(title, "relay recovery");
                Response::Opened {
                    session: "shell/accepted-once".into(),
                }
            }
            (Self::File, Request::FetchPath { path, offset }) => {
                assert_eq!((path.as_str(), offset), ("/file", 0));
                Response::PathSlice {
                    total: 3,
                    at_ms: 1,
                    bytes: b"abc".to_vec().into(),
                }
            }
            _ => panic!("unexpected request for {self:?}"),
        }
    }

    fn answered(self, reply: &Response) -> bool {
        match (self, reply) {
            (Self::Directory, Response::Dir { path, .. }) => path == "/after-fault",
            (Self::Session, Response::Opened { session }) => session == "shell/accepted-once",
            (
                Self::File,
                Response::PathSlice {
                    total,
                    at_ms,
                    bytes,
                },
            ) => *total == 3 && *at_ms == 1 && bytes.as_slice() == b"abc",
            _ => false,
        }
    }
}

async fn replay(fault: RelayFault, offer_direct: bool) {
    replay_workload(fault, offer_direct, Workload::Directory).await;
}

async fn replay_workload(fault: RelayFault, offer_direct: bool, workload: Workload) {
    let freeze_relay = fault != RelayFault::None;
    let keep_control = fault != RelayFault::AllTraffic;
    let mut config = iroh_relay::server::ServerConfig::default();
    config.relay = Some(iroh_relay::server::RelayConfig::new((
        std::net::Ipv4Addr::LOCALHOST,
        0,
    )));
    let relay = iroh_relay::server::Server::spawn(config).await.unwrap();
    let upstream = relay.http_addr().unwrap();
    let (gated_url, traffic, _proxy) = relay_gate(upstream, fault).await;
    let server_key = iroh::SecretKey::generate();
    let server = iroh::Endpoint::builder(iroh::endpoint::presets::Minimal)
        .secret_key(server_key.clone())
        .relay_mode(relay_mode(&format!("http://{upstream}")))
        .alpns(vec![ALPN.to_vec()])
        .clear_ip_transports()
        .bind()
        .await
        .unwrap();
    let client = iroh::Endpoint::builder(iroh::endpoint::presets::Minimal)
        .relay_mode(relay_mode(&gated_url))
        .alpns(vec![ALPN.to_vec()])
        .clear_ip_transports()
        .bind_addr("127.0.0.1:0")
        .unwrap()
        .bind()
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(8), async {
        tokio::join!(client.online(), server.online());
    })
    .await
    .unwrap();
    let (_root, node, mut peer, _unused) =
        fixture_on_relay(server.id().to_string(), &gated_url).await;
    let (line, original) = tokio::time::timeout(Duration::from_secs(8), async {
        tokio::join!(
            node.line_to(&client, &peer, wires::Proto::Main),
            accept(&server)
        )
    })
    .await
    .unwrap();
    let line = line.map_err(|e| unreached_words(&peer.name, e)).unwrap();
    assert!(
        line.conn
            .paths()
            .iter()
            .any(|path| path.is_selected() && path.is_relay())
    );

    let send = client
        .watch_relay_send(server.id(), gated_url.parse().unwrap())
        .unwrap();
    let warm = Request::Ls {
        path: "/before-fault".into(),
    };
    let warm_deadline = tokio::time::Instant::now() + Duration::from_secs(4);
    let (answer, served) = tokio::join!(
        node.ask_on_line_within(&client, &peer, &warm, &line, warm_deadline),
        tokio::time::timeout(Duration::from_secs(4), async {
            let (send, recv) = original.accept_bi().await.unwrap();
            reply_to_directory(send, recv, Duration::ZERO).await;
        }),
    );
    served.unwrap();
    assert!(matches!(answer.unwrap(), Response::Dir { path, .. } if path == "/before-fault"));
    let (offered, queued, flushed) = (
        send.offered_at().unwrap(),
        send.queued_at().unwrap(),
        send.flushed_at().unwrap(),
    );
    assert!(offered <= queued && queued <= flushed);
    drop(send);

    let direct = if offer_direct {
        let endpoint = iroh::Endpoint::builder(iroh::endpoint::presets::Minimal)
            .secret_key(server_key)
            .relay_mode(iroh::RelayMode::Disabled)
            .alpns(vec![ALPN.to_vec()])
            .clear_ip_transports()
            .bind_addr("127.0.0.1:0")
            .unwrap()
            .bind()
            .await
            .unwrap();
        peer.addrs = local_addrs(&endpoint);
        assert!(!peer.addrs.is_empty());
        prove_direct_path(&endpoint).await;
        let serving = tokio::spawn(async move {
            let connection = accept(&endpoint).await;
            assert!(
                connection
                    .paths()
                    .iter()
                    .any(|p| p.is_selected() && !p.is_relay())
            );
            let (send, recv) = connection.accept_bi().await.unwrap();
            reply_to_directory(send, recv, Duration::ZERO).await;
            connection.closed().await;
        });
        Some(Aborts(Some(serving)))
    } else {
        None
    };
    if keep_control {
        *node.ears.lock().unwrap() = Some(Arc::new(client.clone()));
    }
    let retries_before = node.wires.counts.reads_retried.load(Ordering::Relaxed);
    let upgrades_before = traffic.upgrades.load(Ordering::Relaxed);
    traffic.frozen.store(freeze_relay, Ordering::Release);
    let _reverse_traffic = (fault == RelayFault::OutboundDatagrams).then(|| {
        let original = original.clone();
        Aborts(Some(tokio::spawn(async move {
            let mut ticks = tokio::time::interval(Duration::from_millis(125));
            ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                ticks.tick().await;
                for path in original.paths().iter().filter(|path| path.is_selected()) {
                    path.ping();
                }
            }
        })))
    });
    let delivered = Arc::new(AtomicU64::new(0));
    let _reply = if freeze_relay && !keep_control {
        None
    } else {
        Some(Aborts(Some(tokio::spawn({
            let original = original.clone();
            let delivered = delivered.clone();
            async move {
                while let Ok((mut send, mut recv)) = original.accept_bi().await {
                    let frame = recv.read_to_end(MAX_FRAME).await.unwrap();
                    let reply = workload.response(proto::question(&frame).unwrap());
                    delivered.fetch_add(1, Ordering::Relaxed);
                    if !freeze_relay {
                        tokio::time::sleep(Duration::from_millis(2_750)).await;
                    }
                    send.write_all(&proto::encode(&reply).unwrap())
                        .await
                        .unwrap();
                    send.finish().unwrap();
                }
            }
        }))))
    };
    let began = tokio::time::Instant::now();
    let request = workload.request();
    let answer = node
        .ask_on_line_within(
            &client,
            &peer,
            &request,
            &line,
            began + Duration::from_secs(10),
        )
        .await;
    let elapsed = began.elapsed();
    let blocked_outbound = traffic.discarded_outbound.load(Ordering::Relaxed);
    let blocked_inbound = traffic.discarded_inbound.load(Ordering::Relaxed);
    eprintln!(
        "relay-no-ack replay: direct={offer_direct}, elapsed={elapsed:?}, dropped_out={blocked_outbound}, dropped_in={blocked_inbound}, reply={answer:?}"
    );
    let retries = node.wires.counts.reads_retried.load(Ordering::Relaxed) - retries_before;
    if keep_control && freeze_relay {
        let pongs = traffic.old_pongs.load(Ordering::Relaxed);
        let fresh = traffic.fresh_datagrams.load(Ordering::Relaxed);
        let old_reverse = traffic.old_reverse_datagrams.load(Ordering::Relaxed);
        eprintln!(
            "relay-data stall: fault={fault:?}, dropped={blocked_outbound}, old_pongs={pongs}, old_reverse={old_reverse}, fresh_datagrams={fresh}, elapsed={elapsed:?}"
        );
        assert!(
            blocked_outbound > 0,
            "must drop peer data on the old socket"
        );
        assert!(pongs > 0, "the old relay must still answer control pings");
        if fault == RelayFault::OutboundDatagrams {
            assert_eq!(blocked_inbound, 0);
            assert!(
                old_reverse >= 4,
                "the old relay must forward reverse peer data"
            );
        }
        assert!(
            answer.as_ref().is_ok_and(|reply| workload.answered(reply)),
            "the original QUIC request must get its {workload:?} reply through the replacement relay socket"
        );
        assert!(fresh > 0);
        assert_eq!(
            traffic.upgrades.load(Ordering::Relaxed),
            upgrades_before + 1
        );
        assert!(elapsed < Duration::from_secs(5));
        assert_eq!(
            retries, 0,
            "recover the existing stream without an application retry"
        );
        assert!(line.conn.close_reason().is_none());
        tokio::time::sleep(Duration::from_millis(250)).await;
        assert_eq!(delivered.load(Ordering::Relaxed), 1);
    } else if freeze_relay {
        assert!(blocked_outbound > 0);
        if direct.is_some() {
            assert!(
                matches!(answer.unwrap(), Response::Dir { path, .. } if path == "/after-fault")
            );
            assert_eq!(retries, 1);
            assert!(elapsed < Duration::from_secs(4));
            assert!(line.conn.close_reason().is_none());
        } else {
            assert!(answer.is_err());
        }
    } else {
        assert_eq!(blocked_outbound, 0);
        assert!(matches!(answer.unwrap(), Response::Dir { path, .. } if path == "/after-fault"));
        assert_eq!(
            retries, 0,
            "an acknowledged request may be slow without a path failure"
        );
        assert!(elapsed >= Duration::from_millis(2_750));
        assert_eq!(traffic.upgrades.load(Ordering::Relaxed), upgrades_before);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_written_directory_without_ack_fails_when_its_only_relay_is_silent() {
    replay(RelayFault::AllTraffic, false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_written_directory_without_ack_recovers_on_a_live_direct_path() {
    replay(RelayFault::AllTraffic, true).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_acknowledged_directory_does_not_open_a_backup_for_a_slow_reply() {
    replay(RelayFault::None, true).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_relay_with_live_control_and_stalled_peer_data_recovers_the_pending_stream() {
    replay(RelayFault::PeerDatagrams, false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_relay_with_reverse_traffic_recovers_an_unacknowledged_request() {
    replay(RelayFault::OutboundDatagrams, false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_sided_relay_stall_recovers_the_original_session_creation() {
    replay_workload(RelayFault::OutboundDatagrams, false, Workload::Session).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_sided_relay_stall_recovers_the_original_file_slice() {
    replay_workload(RelayFault::OutboundDatagrams, false, Workload::File).await;
}

async fn replay_tunnel(connect: bool, half_close: bool) {
    let mut config = iroh_relay::server::ServerConfig::default();
    config.relay = Some(iroh_relay::server::RelayConfig::new((
        std::net::Ipv4Addr::LOCALHOST,
        0,
    )));
    let relay = iroh_relay::server::Server::spawn(config).await.unwrap();
    let address = relay.http_addr().unwrap();
    let (gated_url, traffic, _gate) = relay_gate(address, RelayFault::OutboundDatagrams).await;
    let alpn = khor_net::endpoint::TUNNEL_ALPN;
    let server = iroh::Endpoint::builder(iroh::endpoint::presets::Minimal)
        .relay_mode(relay_mode(&format!("http://{address}")))
        .alpns(vec![alpn.to_vec()])
        .clear_ip_transports()
        .bind()
        .await
        .unwrap();
    let client = iroh::Endpoint::builder(iroh::endpoint::presets::Minimal)
        .relay_mode(relay_mode(&gated_url))
        .clear_ip_transports()
        .bind()
        .await
        .unwrap();
    let (client_conn, server_conn) = tokio::time::timeout(Duration::from_secs(8), async {
        tokio::join!(
            async {
                client.online().await;
                let address =
                    iroh::EndpointAddr::new(server.id()).with_relay_url(gated_url.parse().unwrap());
                client.connect(address, alpn).await.unwrap()
            },
            async {
                server.online().await;
                accept(&server).await
            },
        )
    })
    .await
    .unwrap();
    assert!(
        client_conn
            .paths()
            .iter()
            .any(|path| path.is_selected() && path.is_relay())
    );

    let origin = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let target = origin.local_addr().unwrap().to_string();
    let _target = Aborts(Some(tokio::spawn(async move {
        let (stream, _) = origin.accept().await.unwrap();
        let (mut read, mut write) = stream.into_split();
        tokio::io::copy(&mut read, &mut write).await.unwrap();
    })));
    let tunnel = server_conn.clone();
    let _exit = Aborts(Some(tokio::spawn(async move {
        let (send, recv) = tunnel.accept_bi().await.unwrap();
        crate::tunnel::serve_stream(send, recv, true).await.unwrap();
    })));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let borrow = Arc::new(crate::tunnel::Borrow::new(
        client.clone(),
        client_conn.clone(),
    ));
    let head = format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n\r\n");
    let _entrance = Aborts(Some(tokio::spawn(async move {
        if connect {
            crate::tunnel::serve_proxy(borrow, listener, Arc::new(|_| {}))
                .await
                .unwrap();
        } else {
            crate::tunnel::serve_fixed(borrow, listener, target)
                .await
                .unwrap();
        }
    })));
    let mut user = BufReader::new(TcpStream::connect(address).await.unwrap());
    tokio::time::timeout(Duration::from_secs(5), async {
        if connect {
            user.get_mut().write_all(head.as_bytes()).await.unwrap();
            let mut line = String::new();
            user.read_line(&mut line).await.unwrap();
            assert!(line.starts_with("HTTP/1.1 200"));
            loop {
                line.clear();
                assert!(user.read_line(&mut line).await.unwrap() > 0);
                if line == "\r\n" {
                    break;
                }
            }
        }
        user.get_mut().write_all(b"warm").await.unwrap();
        let mut warm = [0; 4];
        user.read_exact(&mut warm).await.unwrap();
        assert_eq!(&warm, b"warm");
    })
    .await
    .unwrap();
    traffic.frozen.store(true, Ordering::Release);
    assert!(client.check_relay_for_demand(gated_url.parse().unwrap()));
    let _reverse = Aborts(Some(tokio::spawn(async move {
        let mut beat = tokio::time::interval(Duration::from_millis(125));
        beat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            beat.tick().await;
            for path in server_conn.paths().iter().filter(|path| path.is_selected()) {
                path.ping();
            }
        }
    })));
    let began = tokio::time::Instant::now();
    user.get_mut().write_all(b"once").await.unwrap();
    if half_close {
        user.get_mut().shutdown().await.unwrap();
    }
    let mut echo = [0; 4];
    let result = tokio::time::timeout(Duration::from_secs(6), user.read_exact(&mut echo)).await;
    let reverse = traffic.old_reverse_datagrams.load(Ordering::Relaxed);
    let pongs = traffic.old_pongs.load(Ordering::Relaxed);
    let fresh = traffic.fresh_datagrams.load(Ordering::Relaxed);
    eprintln!(
        "relay stream recovery: connect={connect}, half_close={half_close}, elapsed={:?}, pongs={pongs}, reverse={reverse}, fresh={fresh}",
        began.elapsed()
    );
    assert!(pongs > 0 && reverse >= 4);
    assert!(
        matches!(result, Ok(Ok(_))),
        "the original byte pipe must recover"
    );
    assert_eq!(&echo, b"once");
    assert!(fresh > 0 && client_conn.close_reason().is_none());
    if half_close {
        let bytes = tokio::time::timeout(Duration::from_secs(2), user.read(&mut echo))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            bytes, 0,
            "FIN arrives after the last bytes without a duplicate"
        );
    } else {
        user.get_mut().write_all(b"next").await.unwrap();
        tokio::time::timeout(Duration::from_secs(2), user.read_exact(&mut echo))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(&echo, b"next", "the first write must not appear twice");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_sided_relay_stall_recovers_a_fixed_terminal_pipe() {
    replay_tunnel(false, false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_sided_relay_stall_recovers_an_active_borrow_tunnel() {
    replay_tunnel(true, false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_sided_relay_stall_recovers_a_half_closed_borrow_tunnel() {
    replay_tunnel(true, true).await;
}
