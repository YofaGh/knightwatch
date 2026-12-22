use std::{
    net::IpAddr,
    pin::Pin,
    task::{Context, Poll},
};
use tokio::{
    io::{AsyncRead, AsyncWrite, Result},
    net::TcpStream,
};

use super::ws_adapter::WebSocketAdapter;

#[derive(Debug)]
pub enum Transport {
    Tcp(Box<TcpStream>),
    /// The address is the client's, which behind a proxy is not the peer's.
    WebSocket(Box<WebSocketAdapter<TcpStream>>, Option<IpAddr>),
}

impl Transport {
    pub fn new_tcp(stream: TcpStream) -> Self {
        Self::Tcp(Box::new(stream))
    }

    /// The remote address, used to rate-limit logins.
    pub fn peer_ip(&self) -> Option<IpAddr> {
        match self {
            Self::Tcp(stream) => stream.peer_addr().ok().map(|a| a.ip().to_canonical()),
            Self::WebSocket(_, ip) => *ip,
        }
    }

    pub fn new_websocket(
        ws: tokio_tungstenite::WebSocketStream<TcpStream>,
        ip: Option<IpAddr>,
    ) -> Self {
        Self::WebSocket(Box::new(WebSocketAdapter::new(ws)), ip)
    }
}

impl AsyncRead for Transport {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context,
        buf: &mut tokio::io::ReadBuf,
    ) -> Poll<Result<()>> {
        match &mut *self {
            Self::Tcp(stream) => Pin::new(stream.as_mut()).poll_read(cx, buf),
            Self::WebSocket(adapter, _) => Pin::new(adapter.as_mut()).poll_read(cx, buf),
        }
    }
}

impl AsyncWrite for Transport {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context, buf: &[u8]) -> Poll<Result<usize>> {
        match &mut *self {
            Self::Tcp(stream) => Pin::new(stream.as_mut()).poll_write(cx, buf),
            Self::WebSocket(adapter, _) => Pin::new(adapter.as_mut()).poll_write(cx, buf),
        }
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context) -> Poll<Result<()>> {
        match &mut *self {
            Self::Tcp(stream) => Pin::new(stream.as_mut()).poll_flush(cx),
            Self::WebSocket(adapter, _) => Pin::new(adapter.as_mut()).poll_flush(cx),
        }
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context) -> Poll<Result<()>> {
        match &mut *self {
            Self::Tcp(stream) => Pin::new(stream.as_mut()).poll_shutdown(cx),
            Self::WebSocket(adapter, _) => Pin::new(adapter.as_mut()).poll_shutdown(cx),
        }
    }
}
