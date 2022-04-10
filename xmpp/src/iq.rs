use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};
use xmpp_parsers::iq::Iq;

#[derive(Debug, Default)]
struct IqFutureState {
    waker: Option<Waker>,
    result: Option<Iq>,
}

#[derive(Clone, Debug, Default)]
pub struct IqFuture {
    state: Arc<Mutex<IqFutureState>>,
}

impl IqFuture {
    fn received_result(&self, result: Iq) {
        let mut state = self.state.lock().unwrap();
        state.result = Some(result);
        if let Some(waker) = state.waker.take() {
            waker.wake()
        }
    }
}

impl Future for IqFuture {
    type Output = Iq;
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let mut state = self.state.lock().unwrap();
        if let Some(result) = state.result.take() {
            Poll::Ready(result)
        } else {
            state.waker = Some(cx.waker().clone());
            Poll::Pending
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct IqHandler {
    ongoing_requests: HashMap<String, IqFuture>,
}

impl IqHandler {
    pub fn received_result(&mut self, iq: Iq) {
        if let Some(fut) = self.ongoing_requests.remove(&iq.id) {
            fut.received_result(iq);
        }
    }

    pub fn request(&mut self, iq_id: String) -> IqFuture {
        let fut = IqFuture::default();
        self.ongoing_requests.insert(iq_id, fut.clone());
        fut
    }
}
