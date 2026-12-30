//! Lets the Python bots join over NetherNet: every TCP connection to 127.0.0.1:<listen> becomes one
//! WebRTC client of the server at 127.0.0.1:<server>. Frames on the TCP side: u32 LE length + batch.
//! cargo run --release -p ceres-net --example nethernet_bridge -- <listen> <server>
use bytes::BytesMut;
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use webrtc::data_channel::DataChannelEvent;
use webrtc::peer_connection::{
    PeerConnection, PeerConnectionBuilder, PeerConnectionEventHandler, RTCConfigurationBuilder, RTCIceGatheringState,
    RTCSessionDescription,
};

struct Gathered(mpsc::UnboundedSender<()>);

#[async_trait::async_trait]
impl PeerConnectionEventHandler for Gathered {
    async fn on_ice_gathering_state_change(&self, state: RTCIceGatheringState) {
        if state == RTCIceGatheringState::Complete {
            let _ = self.0.send(());
        }
    }
}

type Failure = Box<dyn std::error::Error + Send + Sync>;

async fn serve(tcp: TcpStream, server: u16) -> Result<(), Failure> {
    tcp.set_nodelay(true)?;
    let (tx, mut rx) = mpsc::unbounded_channel();
    let pc = PeerConnectionBuilder::new()
        .with_configuration(RTCConfigurationBuilder::new().build())
        .with_handler(Arc::new(Gathered(tx)))
        .with_udp_addrs(vec!["127.0.0.1:0".to_string()])
        .build()
        .await?;
    let dc = pc.create_data_channel("ReliableDataChannel", None).await?;
    let offer = pc.create_offer(None).await?;
    pc.set_local_description(offer).await?;
    let _ = tokio::time::timeout(std::time::Duration::from_secs(5), rx.recv()).await;
    let sdp = pc.local_description().await.ok_or("no offer")?.sdp;
    let mut http = TcpStream::connect(("127.0.0.1", server)).await?;
    let head = format!("POST /v1/join/1 HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: {}\r\n\r\n", sdp.len());
    http.write_all(head.as_bytes()).await?;
    http.write_all(sdp.as_bytes()).await?;
    let mut answer = String::new();
    http.read_to_string(&mut answer).await?;
    let (status, body) = answer.split_once("\r\n\r\n").ok_or("bad answer")?;
    if !status.starts_with("HTTP/1.1 200") {
        return Err(status.lines().next().unwrap_or("").to_string().into());
    }
    // the official server sends the body in chunks: only the SDP lines ("v=0") matter
    let body: String = body.split_inclusive('\n').filter(|l| l.as_bytes().get(1) == Some(&b'=')).collect();
    pc.set_remote_description(RTCSessionDescription::answer(body)?).await?;

    let (mut from_bot, mut to_bot) = tcp.into_split();
    let sender = dc.clone();
    let mut start = Some(async move {
        while let Ok(n) = from_bot.read_u32_le().await {
            let mut body = vec![0; n as usize];
            if from_bot.read_exact(&mut body).await.is_err() {
                break;
            }
            let pieces = body.chunks(200_000).count();
            for (i, piece) in body.chunks(200_000).enumerate() {
                let mut m = BytesMut::with_capacity(piece.len() + 1);
                m.extend_from_slice(&[(pieces - 1 - i) as u8]);
                m.extend_from_slice(piece);
                if sender.send(m).await.is_err() {
                    return;
                }
            }
        }
        let _ = sender.close().await;
    });
    let mut whole = Vec::new();
    while let Some(ev) = dc.poll().await {
        match ev {
            DataChannelEvent::OnOpen => {
                if let Some(s) = start.take() {
                    tokio::spawn(s);
                }
            }
            DataChannelEvent::OnMessage(m) => {
                whole.extend_from_slice(&m.data[1..]);
                if m.data[0] == 0 {
                    to_bot.write_u32_le(whole.len() as u32).await?;
                    to_bot.write_all(&whole).await?;
                    whole.clear();
                }
            }
            DataChannelEvent::OnClose => break,
            _ => {}
        }
    }
    let _ = pc.close().await;
    Ok(())
}

#[tokio::main]
async fn main() -> Result<(), Failure> {
    let ports: Vec<u16> = std::env::args().skip(1).filter_map(|a| a.parse().ok()).collect();
    let [listen, server] = ports[..] else { return Err("usage: nethernet_bridge <listen> <server>".into()) };
    let l = TcpListener::bind(("127.0.0.1", listen)).await?;
    loop {
        let (tcp, _) = l.accept().await?;
        tokio::spawn(async move {
            if let Err(e) = serve(tcp, server).await {
                eprintln!("bridge: {e}");
            }
        });
    }
}
