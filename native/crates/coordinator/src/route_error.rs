use cadence_protocol::CadenceError;

/// A route failure that already knows how the listener should see it. In Rust this is the
/// protocol's `CadenceError`; adapters return it as the call error, never as a parallel event.
pub type RouteError = CadenceError;

pub fn route_error(message: impl Into<String>, retriable: bool, code: Option<String>) -> CadenceError {
    let mut error = CadenceError::new(message);
    error.retriable = retriable;
    error.code = code;
    error
}

/// The route needs a signed-in account before it can play.
pub fn sign_in_required(message: impl Into<String>) -> CadenceError {
    CadenceError::unauthenticated(message)
}
