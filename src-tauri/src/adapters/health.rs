//! 就绪检查用的 HTTP 客户端。
//!
//! 只向本机回环地址发一个 GET 请求。不跟随重定向，不使用代理，响应大小和时间都有上限。

use std::net::SocketAddr;
use std::time::Duration;

use http_body_util::{BodyExt, Empty, Limited};
use hyper::body::Bytes;
use hyper::client::conn::http1;
use hyper::{Request, header};
use hyper_util::rt::TokioIo;
use tokio::net::TcpStream;

const MAX_BODY: usize = 64 * 1024;

pub struct Reply {
    pub status: u16,
    /// 不需要核对内容时为空。
    pub body: Vec<u8>,
}

/// 失败原因直接显示给用户。
pub async fn get(
    address: SocketAddr,
    path: &str,
    with_body: bool,
    limit: Duration,
) -> Result<Reply, String> {
    if !address.ip().is_loopback() {
        return Err("只检查本机回环地址。".into());
    }
    tokio::time::timeout(limit, request(address, path, with_body))
        .await
        .unwrap_or_else(|_| Err(format!("超过 {} 秒没有完整响应。", limit.as_secs_f32())))
}

async fn request(address: SocketAddr, path: &str, with_body: bool) -> Result<Reply, String> {
    let request = Request::get(path)
        .header(header::HOST, address.to_string())
        .header(header::ACCEPT, "*/*")
        .header(header::USER_AGENT, "DevDock")
        .header(header::CONNECTION, "close")
        .body(Empty::<Bytes>::new())
        .map_err(|error| format!("检查地址无效：{error}。"))?;
    let stream = TcpStream::connect(address)
        .await
        .map_err(|error| format!("连接不上：{error}。"))?;
    let not_http = |error: hyper::Error| format!("没有得到 HTTP 响应：{error}。");
    let (mut sender, connection) = http1::handshake(TokioIo::new(stream))
        .await
        .map_err(not_http)?;
    let exchange = async move {
        let response = sender.send_request(request).await.map_err(not_http)?;
        let status = response.status().as_u16();
        let body = if with_body {
            let body = Limited::new(response.into_body(), MAX_BODY);
            let whole = body.collect().await;
            whole
                .map_err(|_| format!("响应不完整，或超过 {} KiB。", MAX_BODY / 1024))?
                .to_bytes()
                .into()
        } else {
            Vec::new()
        };
        Ok(Reply { status, body })
    };
    // 连接需要有人驱动。它先结束时，交换过程会自己得到结果或错误。
    let drive = async {
        let _ = connection.await;
        std::future::pending::<()>().await;
    };
    tokio::select! {
        reply = exchange => reply,
        () = drive => unreachable!("驱动连接的部分不会结束"),
    }
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use super::*;

    const LIMIT: Duration = Duration::from_secs(2);

    /// 回答一次请求。返回地址和收到的请求。
    async fn serve(answer: &'static [u8]) -> (SocketAddr, tokio::task::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let served = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = vec![0; 1024];
            let count = stream.read(&mut request).await.unwrap();
            let _ = stream.write_all(answer).await;
            // 故意不关闭连接，由客户端自己结束。
            tokio::time::sleep(Duration::from_millis(300)).await;
            request.truncate(count);
            String::from_utf8(request).unwrap()
        });
        (address, served)
    }

    #[tokio::test]
    async fn one_plain_request_is_sent_to_the_loopback_address() {
        let answer = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n4\r\n{\"a\"\r\n3\r\n:1}\r\n0\r\n\r\n";
        let (address, served) = serve(answer).await;
        let reply = get(address, "/health?x=1", true, LIMIT).await.unwrap();
        assert_eq!((reply.status, &reply.body[..]), (200, &b"{\"a\":1}"[..]));
        let request = served.await.unwrap();
        assert!(request.starts_with("GET /health?x=1 HTTP/1.1\r\n"));
        assert!(request.contains(&format!("host: {address}")));

        let outside = "192.0.2.1:80".parse().unwrap();
        assert!(get(outside, "/", false, LIMIT).await.is_err());
    }

    #[tokio::test]
    async fn redirects_are_reported_not_followed() {
        let answer =
            b"HTTP/1.1 302 Found\r\nLocation: http://example.com/\r\nContent-Length: 0\r\n\r\n";
        let (address, _served) = serve(answer).await;
        let reply = get(address, "/", true, LIMIT).await.unwrap();
        assert_eq!(reply.status, 302);
    }

    #[tokio::test]
    async fn slow_huge_and_foreign_protocols_end_with_a_reason() {
        let (silent, _served) = serve(b"").await;
        let brief = Duration::from_millis(100);
        assert!(get(silent, "/", true, brief).await.is_err());

        let (huge, _served) = serve(b"HTTP/1.1 200 OK\r\nContent-Length: 99999999\r\n\r\nx").await;
        assert!(get(huge, "/", true, LIMIT).await.is_err());
        // 只看状态码时，正文多大都没有关系。
        let (huge, _served) = serve(b"HTTP/1.1 200 OK\r\nContent-Length: 99999999\r\n\r\nx").await;
        assert_eq!(get(huge, "/", false, LIMIT).await.unwrap().status, 200);

        let (other, _served) = serve(b"SSH-2.0-OpenSSH_9.6\r\n").await;
        assert!(get(other, "/", true, LIMIT).await.is_err());
        let closed = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = closed.local_addr().unwrap();
        drop(closed);
        assert!(get(address, "/", true, LIMIT).await.is_err());
    }
}
