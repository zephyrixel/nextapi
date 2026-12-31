use super::*;
use serde_json::{Value, json};
use tencent_cloud_common::{HttpProfile, Schema};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader},
    net::TcpListener,
};
use tokio_rustls::{
    TlsAcceptor,
    rustls::{ServerConfig, pki_types::PrivatePkcs8KeyDer},
};

async fn bounded(request: impl Future<Output = ()>) {
    tokio::time::timeout(Duration::from_secs(5), request)
        .await
        .unwrap();
}

async fn exchange(socket: impl AsyncRead + AsyncWrite + Unpin, reply: Value) -> Vec<u8> {
    let mut stream = BufReader::new(socket);
    let mut length = None;
    loop {
        let mut line = String::new();
        assert_ne!(stream.read_line(&mut line).await.unwrap(), 0);
        if line == "\r\n" {
            break;
        }
        if let Some(n) = line.to_lowercase().strip_prefix("content-length:") {
            length = Some(n.trim().parse::<usize>().unwrap());
        }
    }
    let mut body = vec![0; length.unwrap()];
    stream.read_exact(&mut body).await.unwrap();
    let content = reply.to_string();
    let response = format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{content}",
        content.len()
    );
    stream.write_all(response.as_bytes()).await.unwrap();
    stream.shutdown().await.unwrap();
    body
}

fn random() -> String {
    hex::encode(rand::random::<[u8; 16]>())
}

#[tokio::test]
async fn tencent_checks_the_business_verdict_and_forwards_the_observed_ip() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let client = SdkClient::builder()
        .credential(Credential::new(random(), random()))
        .http_profile(HttpProfile::builder().schema(Schema::Http).build())
        .endpoint(format!("http://{}", listener.local_addr().unwrap()))
        .client_name("nextapi")
        .build()
        .unwrap();
    let verifier = Verifier::Tencent {
        client,
        app_id: 1,
        app_secret_key: random(),
    };
    let ip = listener.local_addr().unwrap().ip();
    let proof = json!({"ticket":random(),"randstr":random()});
    let input = proof.to_string();
    assert!(!verifier.verify("{}", ip).await);
    for code in [1, 0, 9] {
        let request = async {
            let (socket, _) = listener.accept().await.unwrap();
            let body = exchange(
                socket,
                json!({"Response":{"RequestId":random(),"CaptchaCode":code}}),
            )
            .await;
            let fields: Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(fields["UserIp"], ip.to_string());
            assert_eq!(fields["Ticket"], proof["ticket"]);
            assert_eq!(fields["Randstr"], proof["randstr"]);
        };
        let (verified, ()) = tokio::join!(verifier.verify(&input, ip), bounded(request));
        assert_eq!(verified, code == 1);
    }
}

#[tokio::test]
async fn aliyun_requires_both_api_and_scene_success() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let fixture = rcgen::generate_simple_self_signed(vec![addr.ip().to_string()]).unwrap();
    let root = reqwest::Certificate::from_der(fixture.cert.der()).unwrap();
    let tls = ServerConfig::builder_with_provider(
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
    let acceptor = TlsAcceptor::from(std::sync::Arc::new(tls));
    let http = reqwest::Client::builder()
        .no_proxy()
        .add_root_certificate(root)
        .build()
        .unwrap();
    let client = AliyunCaptchaClient::new(
        random(),
        random(),
        CaptchaEndpoint::Custom(addr.to_string()),
    )
    .unwrap()
    .with_http_client(http);
    let scene_id = random();
    let verifier = Verifier::Aliyun {
        client,
        region: Region::Cn,
        prefix: random(),
        scene_id: scene_id.clone(),
    };
    let proof = random();
    for (success, result) in [(true, true), (true, false), (false, true)] {
        let request = async {
            let socket = acceptor
                .accept(listener.accept().await.unwrap().0)
                .await
                .unwrap();
            let body = exchange(
                socket,
                json!({"Success":success,"Result":{"VerifyResult":result}}),
            )
            .await;
            let params: std::collections::HashMap<String, String> =
                serde_urlencoded::from_bytes(&body).unwrap();
            assert_eq!(params["SceneId"], scene_id);
            assert_eq!(params["CaptchaVerifyParam"], proof);
        };
        let (verified, ()) = tokio::join!(verifier.verify(&proof, addr.ip()), bounded(request));
        assert_eq!(verified, success && result);
    }
}
