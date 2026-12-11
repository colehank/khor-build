use super::*;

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

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_remote_directory_can_open_while_metadata_reads_are_stalled() {
    const BACKGROUND_READS: usize = 100;
    let server = local_peer().await;
    let healthy = local_peer().await;
    let (_root, node, mut peer, ep) = fixture_for(server.id().to_string()).await;
    peer.addrs = local_addrs(&server);
    assert!(!peer.addrs.is_empty());

    let healthy_id = healthy.id().to_string();
    let healthy_peer = {
        let loaded = node.devices_loaded().unwrap();
        loaded
            .doc
            .upsert(&healthy_id, "healthy", &local_addrs(&healthy))
            .unwrap();
        let mut store = loaded.store;
        store.flush(&loaded.doc).unwrap();
        node.devices()
            .unwrap()
            .into_iter()
            .find(|device| device.id == healthy_id)
            .unwrap()
    };
    let _healthy = Aborts(Some(tokio::spawn(async move {
        let conn = accept(&healthy).await;
        let (mut send, mut recv) = conn.accept_bi().await.unwrap();
        let frame = recv.read_to_end(MAX_FRAME).await.unwrap();
        assert!(matches!(
            proto::question(&frame).unwrap(),
            Request::Sessions
        ));
        send.write_all(&proto::encode(&Response::SessionRows { rows: Vec::new() }).unwrap())
            .await
            .unwrap();
        send.finish().unwrap();
        conn.closed().await;
    })));

    let (seen, mut stalled) = tokio::sync::mpsc::unbounded_channel();
    let _serving = Aborts(Some(tokio::spawn(async move {
        let conn = accept(&server).await;
        let mut pending = Vec::new();
        while let Ok((mut send, mut recv)) = conn.accept_bi().await {
            let frame = recv.read_to_end(MAX_FRAME).await.unwrap();
            match proto::question(&frame).unwrap() {
                Request::Stat { .. } => {
                    pending.push(send);
                    let _ = seen.send(());
                }
                Request::Ls { path } => {
                    let frame = proto::encode(&Response::Dir {
                        path,
                        entries: Vec::new(),
                        truncated: false,
                    })
                    .unwrap();
                    send.write_all(&frame).await.unwrap();
                    send.finish().unwrap();
                }
                Request::Reach { .. } => {
                    let frame = proto::encode(&Response::Reached {
                        port: 7000,
                        cookie: "terminal".into(),
                    })
                    .unwrap();
                    send.write_all(&frame).await.unwrap();
                    send.finish().unwrap();
                }
                other => panic!("unexpected request: {other:?}"),
            }
        }
    })));
    node.line_to(&ep, &peer, wires::Proto::Main)
        .await
        .map_err(|error| unreached_words(&peer.name, error))
        .unwrap();
    let node = std::sync::Arc::new(node);
    let mut background = tokio::task::JoinSet::new();
    for index in 0..BACKGROUND_READS {
        let (node, ep, peer) = (node.clone(), ep.clone(), peer.clone());
        background.spawn(async move {
            node.ask_on(
                &ep,
                &peer,
                &Request::Stat {
                    path: format!("/metadata-{index}"),
                },
            )
            .await
        });
    }
    tokio::time::timeout(Duration::from_secs(3), stalled.recv())
        .await
        .expect("the peer must receive background work before the foreground read")
        .expect("the peer must stay connected");
    // On an unbounded sender the peer reaches its stream limit. A sender
    // with admission control keeps these reads pending and leaves room.
    let _ = tokio::time::timeout(Duration::from_secs(1), async {
        for _ in 1..BACKGROUND_READS {
            stalled.recv().await.unwrap();
        }
    })
    .await;
    let reach = Request::Reach {
        session: "shell/test".into(),
    };
    let within = Duration::from_secs(2);
    let (directory, terminal, independent) = tokio::join!(
        tokio::time::timeout(within, node.ls_with(&ep, &peer.name, "/foreground")),
        tokio::time::timeout(within, node.ask_on(&ep, &peer, &reach)),
        tokio::time::timeout(within, node.ask_on(&ep, &healthy_peer, &Request::Sessions)),
    );
    assert!(matches!(independent, Ok(Ok(Response::SessionRows { .. }))));
    let (path, _, _) = directory
        .expect("active metadata reads must leave room to open a directory")
        .unwrap();
    assert_eq!(path, "/foreground");
    assert!(matches!(
        terminal,
        Ok(Ok(Response::Reached { port: 7000, .. }))
    ));
    background.abort_all();
}
