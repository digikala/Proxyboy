//! Body plumbing: a pass-through body that copies what it forwards into a capture buffer.

use crate::flow::CapturedBody;
use bytes::Bytes;
use http_body_util::{combinators::BoxBody, BodyExt, Full};
use hyper::body::{Body, Frame, SizeHint};
use std::io;
use std::pin::Pin;
use std::task::{Context, Poll};

/// The one body type used on both sides of the pipeline.
pub type ProxyBody = BoxBody<Bytes, io::Error>;

/// Default per-body capture limit. Larger bodies are still forwarded in full.
pub const DEFAULT_BODY_CAP: usize = 10 * 1024 * 1024;

pub fn full_body(data: impl Into<Bytes>) -> ProxyBody {
    Full::new(data.into())
        .map_err(|never| match never {})
        .boxed()
}

pub fn empty_body() -> ProxyBody {
    full_body(Bytes::new())
}

/// How a teed body finished.
pub enum BodyEnd {
    /// Every frame was forwarded.
    Complete,
    /// The body errored while streaming.
    Error(String),
    /// The consumer went away before the end (client disconnect, cancelled request).
    Dropped,
}

type DoneFn = Box<dyn FnOnce(CapturedBody, BodyEnd) + Send + Sync>;

/// Forwards frames untouched while keeping a copy of the data, up to `cap` bytes.
/// `on_done` runs exactly once: at end of stream, on error, or when dropped early.
pub struct TeeBody<B> {
    inner: B,
    captured: Vec<u8>,
    size: u64,
    cap: usize,
    on_done: Option<DoneFn>,
}

impl<B: Body<Data = Bytes>> TeeBody<B> {
    pub fn new(
        inner: B,
        cap: usize,
        on_done: impl FnOnce(CapturedBody, BodyEnd) + Send + Sync + 'static,
    ) -> Self {
        let mut tee = Self {
            inner,
            captured: Vec::new(),
            size: 0,
            cap,
            on_done: Some(Box::new(on_done)),
        };
        // Bodiless messages (HEAD, 204, 304) may never be polled, so settle them now.
        if tee.inner.is_end_stream() {
            tee.finish(BodyEnd::Complete);
        }
        tee
    }
}

impl<B> TeeBody<B> {
    fn finish(&mut self, end: BodyEnd) {
        if let Some(on_done) = self.on_done.take() {
            let body = CapturedBody {
                data: std::mem::take(&mut self.captured).into(),
                size: self.size,
                truncated: self.size > self.cap as u64,
            };
            on_done(body, end);
        }
    }
}

impl<B> Body for TeeBody<B>
where
    B: Body<Data = Bytes> + Unpin,
    B::Error: std::fmt::Display,
{
    type Data = Bytes;
    type Error = io::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, io::Error>>> {
        let this = &mut *self;
        match Pin::new(&mut this.inner).poll_frame(cx) {
            Poll::Pending => Poll::Pending,
            Poll::Ready(Some(Ok(frame))) => {
                if let Some(data) = frame.data_ref() {
                    this.size += data.len() as u64;
                    let room = this.cap.saturating_sub(this.captured.len());
                    this.captured
                        .extend_from_slice(&data[..data.len().min(room)]);
                }
                Poll::Ready(Some(Ok(frame)))
            }
            Poll::Ready(Some(Err(err))) => {
                let message = err.to_string();
                this.finish(BodyEnd::Error(message.clone()));
                Poll::Ready(Some(Err(io::Error::other(message))))
            }
            Poll::Ready(None) => {
                this.finish(BodyEnd::Complete);
                Poll::Ready(None)
            }
        }
    }

    fn is_end_stream(&self) -> bool {
        self.inner.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        self.inner.size_hint()
    }
}

impl<B> Drop for TeeBody<B> {
    fn drop(&mut self) {
        self.finish(BodyEnd::Dropped);
    }
}

/// Reads a whole body into memory, keeping at most `cap` bytes but draining all of it.
pub async fn collect_capped<B>(body: B, cap: usize) -> CapturedBody
where
    B: Body<Data = Bytes> + Unpin,
{
    let mut body = body;
    let mut data = Vec::new();
    let mut size = 0u64;
    while let Some(Ok(frame)) = body.frame().await {
        if let Some(chunk) = frame.data_ref() {
            size += chunk.len() as u64;
            let room = cap.saturating_sub(data.len());
            data.extend_from_slice(&chunk[..chunk.len().min(room)]);
        }
    }
    CapturedBody {
        data: data.into(),
        size,
        truncated: size > cap as u64,
    }
}

/// Outcome of [`collect_limited`].
pub enum Collected {
    /// The whole body, which fitted within the limit.
    Whole(Bytes),
    /// The body is larger than the limit. This is the same body, nothing lost, still streaming.
    TooLarge(ProxyBody),
    /// The body broke off while it was being read.
    Failed(io::Error),
}

/// Reads a body into memory if it is at most `limit` bytes. A larger body is handed back
/// intact, so the caller can still forward it.
pub async fn collect_limited(mut body: ProxyBody, limit: usize) -> Collected {
    let mut data = Vec::new();
    loop {
        match body.frame().await {
            None => return Collected::Whole(data.into()),
            Some(Err(err)) => return Collected::Failed(err),
            Some(Ok(frame)) => {
                if let Some(chunk) = frame.data_ref() {
                    data.extend_from_slice(chunk);
                    if data.len() > limit {
                        return Collected::TooLarge(
                            PrefixedBody {
                                prefix: Some(data.into()),
                                rest: body,
                            }
                            .boxed(),
                        );
                    }
                }
            }
        }
    }
}

/// A body that yields bytes already read from it, then the remainder.
struct PrefixedBody {
    prefix: Option<Bytes>,
    rest: ProxyBody,
}

impl Body for PrefixedBody {
    type Data = Bytes;
    type Error = io::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, io::Error>>> {
        if let Some(prefix) = self.prefix.take() {
            return Poll::Ready(Some(Ok(Frame::data(prefix))));
        }
        Pin::new(&mut self.rest).poll_frame(cx)
    }

    fn is_end_stream(&self) -> bool {
        self.prefix.is_none() && self.rest.is_end_stream()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[tokio::test]
    async fn tee_reports_the_forwarded_bytes() {
        let seen = Arc::new(Mutex::new(None));
        let sink = Arc::clone(&seen);
        let tee = TeeBody::new(full_body("hello"), 1024, move |body, end| {
            *sink.lock().unwrap() = Some((body, matches!(end, BodyEnd::Complete)));
        });
        let forwarded = tee.collect().await.unwrap().to_bytes();
        assert_eq!(&forwarded[..], b"hello");
        let (body, complete) = seen.lock().unwrap().take().expect("on_done ran");
        assert!(complete);
        assert_eq!(&body.data[..], b"hello");
        assert_eq!(body.size, 5);
        assert!(!body.truncated);
    }

    #[tokio::test]
    async fn tee_caps_the_copy_but_forwards_everything() {
        let seen = Arc::new(Mutex::new(None));
        let sink = Arc::clone(&seen);
        let tee = TeeBody::new(full_body("0123456789"), 4, move |body, _| {
            *sink.lock().unwrap() = Some(body);
        });
        let forwarded = tee.collect().await.unwrap().to_bytes();
        assert_eq!(forwarded.len(), 10);
        let body = seen.lock().unwrap().take().unwrap();
        assert_eq!(&body.data[..], b"0123");
        assert_eq!(body.size, 10);
        assert!(body.truncated);
    }

    #[tokio::test]
    async fn collect_limited_returns_small_bodies_whole() {
        match collect_limited(full_body("hello"), 16).await {
            Collected::Whole(bytes) => assert_eq!(&bytes[..], b"hello"),
            _ => panic!("expected the whole body"),
        }
    }

    #[tokio::test]
    async fn collect_limited_hands_back_large_bodies_intact() {
        let Collected::TooLarge(body) = collect_limited(full_body("0123456789"), 4).await else {
            panic!("expected TooLarge")
        };
        assert_eq!(&body.collect().await.unwrap().to_bytes()[..], b"0123456789");
    }

    #[test]
    fn empty_body_settles_without_being_polled() {
        let seen = Arc::new(Mutex::new(false));
        let sink = Arc::clone(&seen);
        let _tee = TeeBody::new(empty_body(), 16, move |_, end| {
            *sink.lock().unwrap() = matches!(end, BodyEnd::Complete);
        });
        assert!(*seen.lock().unwrap());
    }
}
