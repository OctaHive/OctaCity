use octacity_server_store::StoreError;
use std::{
  future::{Future, poll_fn},
  pin::Pin,
  task::Poll,
};

type Timer = Pin<Box<dyn Future<Output = ()> + Send>>;

/// Starts a fresh deadline for each admission storage or authorization call.
/// The composition root supplies the timer. Ordinary admissions keep their existing deadlines.
#[derive(Clone, Copy, Default)]
pub struct FactoryAdmissionDeadline<'a>(Option<&'a (dyn Fn() -> Timer + Send + Sync)>);

impl<'a> FactoryAdmissionDeadline<'a> {
  /// Supplies a factory for a fresh timer at the start of each operation.
  pub fn new(timer: &'a (dyn Fn() -> Timer + Send + Sync)) -> Self {
    Self(Some(timer))
  }

  pub(crate) async fn run<T, E: From<StoreError>>(self, operation: impl Future<Output = Result<T, E>>) -> Result<T, E> {
    let Some(timer) = self.0 else {
      return operation.await;
    };
    let mut timer = timer();
    let mut operation = std::pin::pin!(operation);
    poll_fn(|cx| match operation.as_mut().poll(cx) {
      Poll::Ready(result) => Poll::Ready(result),
      Poll::Pending if timer.as_mut().poll(cx).is_ready() => Poll::Ready(Err(StoreError::Unavailable.into())),
      Poll::Pending => Poll::Pending,
    })
    .await
  }
}
