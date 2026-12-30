use std::{sync::Arc, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncWriteExt, BufReader},
    net::TcpListener,
    time::timeout,
};
use tokio_rustls::{
    TlsAcceptor,
    rustls::{ServerConfig, pki_types::PrivatePkcs8KeyDer},
};

const LIMIT: Duration = Duration::from_secs(5);

async fn headers(socket: &mut (impl AsyncRead + Unpin), method: &str) {
    let mut lines = BufReader::new(socket).lines();
    assert!(
        lines
            .next_line()
            .await
            .unwrap()
            .unwrap()
            .starts_with(method)
    );
    while !lines.next_line().await.unwrap().unwrap().is_empty() {}
}

#[tokio::test]
async fn connect_validates_tls_and_a_slow_consumer_bounds_the_stream() {
    let proxy = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = proxy.local_addr().unwrap();
    let endpoint = "https://fixture.invalid/chat";
    let fixture = rcgen::generate_simple_self_signed(vec!["fixture.invalid".into()]).unwrap();
    let root = reqwest::Certificate::from_der(fixture.cert.der()).unwrap();
    let config = ServerConfig::builder_with_provider(
        tokio_rustls::rustls::crypto::aws_lc_rs::default_provider().into(),
    )
    .with_safe_default_protocol_versions()
    .unwrap()
    .with_no_client_auth()
    .with_single_cert(
        vec![fixture.cert.der().clone()],
        PrivatePkcs8KeyDer::from(fixture.signing_key.serialize_der()).into(),
    )
    .unwrap();
    let mut writer = tokio::spawn(async move {
        let tls = TlsAcceptor::from(Arc::new(config));
        for trusted in [false, true] {
            let (mut socket, _) = proxy.accept().await.unwrap();
            headers(&mut socket, "CONNECT fixture.invalid:443 ").await;
            socket
                .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
                .await
                .unwrap();
            let start = tokio_rustls::LazyConfigAcceptor::new(Default::default(), socket)
                .await
                .unwrap();
            if !trusted {
                let hello = start.client_hello();
                assert_eq!(hello.server_name(), Some("fixture.invalid"));
                assert_eq!(u16::from(hello.cipher_suites()[0]), 0x1303);
                assert_eq!(u16::from(hello.named_groups().unwrap()[0]), 23);
                assert_eq!(hello.alpn().unwrap().next(), Some(&b"h2"[..]));
            }
            let result = start.into_stream(tls.config().clone()).await;
            if !trusted {
                assert!(result.is_err());
                continue;
            }
            let mut socket = result.unwrap();
            headers(&mut socket, "GET /chat ").await;
            socket
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\ndata: start\n\n",
                )
                .await
                .unwrap();
            let block = [b'x'; 16384];
            for _ in 0..2048 {
                if socket.write_all(&block).await.is_err() {
                    return;
                }
            }
            panic!("slow consumer did not stop 32 MiB producer");
        }
    });
    let client = || {
        reqwest::Client::builder()
            .connect_timeout(LIMIT)
            .proxy(reqwest::Proxy::https(format!("http://{addr}")).unwrap())
            .read_timeout(LIMIT)
    };
    let template: outbound::TlsProfile = serde_json::from_value(serde_json::json!({
        "cipher_suites":[0x1303,0x1301],"groups":[23,29],"http2":true,"tls13_only":true
    }))
    .unwrap();
    let error = template
        .client(LIMIT, Some(format!("http://{addr}").parse().unwrap()))
        .unwrap()
        .get(endpoint)
        .send()
        .await
        .unwrap_err();
    assert!(error.is_connect());
    let mut response = client()
        .add_root_certificate(root)
        .build()
        .unwrap()
        .get(endpoint)
        .send()
        .await
        .unwrap();
    let mut prefix = Vec::new();
    while prefix.len() < 13 {
        prefix.extend(response.chunk().await.unwrap().unwrap());
    }
    assert!(prefix.starts_with(b"data: start\n\n"));
    assert!(
        timeout(Duration::from_millis(120), &mut writer)
            .await
            .is_err()
    );
    drop(response);
    timeout(LIMIT, writer).await.unwrap().unwrap();
}
