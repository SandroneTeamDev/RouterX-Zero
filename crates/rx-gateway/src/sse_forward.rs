//! Stream an upstream SSE body through to the client unchanged.

use bytes::Bytes;
use http_body_util::BodyExt;
use hyper::body::Frame;

use crate::BoxBody;

/// Convert a reqwest byte stream into a hyper body, preserving chunks.
pub fn stream_body(
    resp: reqwest::Response,
) -> BoxBody {
    let stream = resp.bytes_stream();
    let body = http_body_util::StreamBody::new(futures_util::StreamExt::map(stream, |chunk| {
        chunk
            .map(Frame::data)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))
    }));
    BodyExt::boxed(body)
}

/// Read a whole reqwest body into Bytes with a cap.
pub async fn collect_limited(
    resp: reqwest::Response,
    max: usize,
) -> Result<Bytes, String> {
    let mut out = Vec::new();
    let mut stream = resp.bytes_stream();
    use futures_util::StreamExt;
    while let Some(chunk) = stream.next().await {
        let c = chunk.map_err(|e| e.to_string())?;
        if out.len() + c.len() > max {
            return Err("upstream response too large".into());
        }
        out.extend_from_slice(&c);
    }
    Ok(Bytes::from(out))
}
