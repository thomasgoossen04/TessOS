//! Request extractors, response wrappers, and shared managed state.

use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::ops::Deref;
use std::sync::Arc;

use crate::{Error, Headers, Method, Request, Response, Status};

#[cfg(feature = "json")]
use nanoserde::{DeJson, SerJson};

/// Type-indexed map of shared values managed by a [`Router`](crate::Router).
#[derive(Default)]
pub struct StateMap {
    values: HashMap<TypeId, Arc<dyn Any + Send + Sync>>,
}

impl StateMap {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert<T: Send + Sync + 'static>(&mut self, value: T) {
        self.values.insert(TypeId::of::<T>(), Arc::new(value));
    }

    pub fn get<T: Send + Sync + 'static>(&self) -> Option<Arc<T>> {
        self.values
            .get(&TypeId::of::<T>())
            .and_then(|arc| Arc::clone(arc).downcast::<T>().ok())
    }
}

/// Shared application state extracted inside a route handler.
pub struct State<T: Send + Sync + 'static>(Arc<T>);

impl<T: Send + Sync + 'static> State<T> {
    pub fn new(value: T) -> Self {
        Self(Arc::new(value))
    }

    pub fn inner(&self) -> &T {
        &self.0
    }
}

impl<T: Send + Sync + 'static> Clone for State<T> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<T: Send + Sync + 'static> Deref for State<T> {
    type Target = T;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

/// HTML response wrapper (`content-type: text/html; charset=utf-8`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Html(pub String);

impl Html {
    pub fn new(body: impl Into<String>) -> Self {
        Self(body.into())
    }
}

/// Raw request body wrapper.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Body(pub Vec<u8>);

/// Decoded query-string pairs extracted from a request.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Query(pub Vec<(String, String)>);

impl Query {
    pub fn get(&self, name: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    pub fn get_all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> {
        self.0
            .iter()
            .filter(move |(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }
}

/// JSON request extractor and response wrapper backed by `nanoserde`.
#[cfg(feature = "json")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Json<T>(pub T);

#[cfg(feature = "json")]
impl<T> Json<T> {
    pub fn into_inner(self) -> T {
        self.0
    }
}

#[cfg(feature = "json")]
impl<T> Deref for Json<T> {
    type Target = T;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

/// Parses a single captured route segment (or `<path..>` remainder) into a handler argument.
pub trait FromParam: Sized {
    fn from_param(value: &str) -> Result<Self, String>;
}

impl FromParam for String {
    fn from_param(value: &str) -> Result<Self, String> {
        Ok(value.to_string())
    }
}

macro_rules! impl_from_param_parse {
    ($($ty:ty),* $(,)?) => {
        $(
            impl FromParam for $ty {
                fn from_param(value: &str) -> Result<Self, String> {
                    value.parse::<Self>().map_err(|e| format!("invalid parameter `{value}`: {e}"))
                }
            }
        )*
    };
}

impl_from_param_parse!(
    bool, char, i8, i16, i32, i64, i128, isize, u8, u16, u32, u64, u128, usize, f32, f64
);

/// Extracts a typed argument from an incoming request and managed state.
///
/// Returning `Err(response)` short-circuits the handler and sends `response` to the client.
pub trait FromRequest: Sized {
    fn from_request(req: &Request, state: &StateMap) -> Result<Self, Response>;
}

impl FromRequest for Request {
    fn from_request(req: &Request, _state: &StateMap) -> Result<Self, Response> {
        Ok(req.clone())
    }
}

impl FromRequest for Method {
    fn from_request(req: &Request, _state: &StateMap) -> Result<Self, Response> {
        Ok(req.method)
    }
}

impl FromRequest for Headers {
    fn from_request(req: &Request, _state: &StateMap) -> Result<Self, Response> {
        Ok(req.headers.clone())
    }
}

impl FromRequest for Query {
    fn from_request(req: &Request, _state: &StateMap) -> Result<Self, Response> {
        Ok(Query(req.query_pairs()))
    }
}

impl FromRequest for Body {
    fn from_request(req: &Request, _state: &StateMap) -> Result<Self, Response> {
        Ok(Body(req.body.clone()))
    }
}

impl FromRequest for Vec<u8> {
    fn from_request(req: &Request, _state: &StateMap) -> Result<Self, Response> {
        Ok(req.body.clone())
    }
}

impl FromRequest for String {
    fn from_request(req: &Request, _state: &StateMap) -> Result<Self, Response> {
        req.text()
            .map_err(|e| Response::text(Status::BAD_REQUEST, e.to_string()))
    }
}

impl<T: Send + Sync + 'static> FromRequest for State<T> {
    fn from_request(_req: &Request, state: &StateMap) -> Result<Self, Response> {
        state.get::<T>().map(State).ok_or_else(|| {
            Response::text(
                Status::INTERNAL_SERVER_ERROR,
                format!("missing managed state `{}`", std::any::type_name::<T>()),
            )
        })
    }
}

#[cfg(feature = "json")]
impl<T: DeJson> FromRequest for Json<T> {
    fn from_request(req: &Request, _state: &StateMap) -> Result<Self, Response> {
        req.json::<T>()
            .map(Json)
            .map_err(|e| Response::text(Status::BAD_REQUEST, e.to_string()))
    }
}

impl<T: FromRequest> FromRequest for Option<T> {
    fn from_request(req: &Request, state: &StateMap) -> Result<Self, Response> {
        Ok(T::from_request(req, state).ok())
    }
}

/// Converts a handler return value into an HTTP [`Response`].
pub trait IntoResponse {
    fn into_response(self) -> Response;
}

impl IntoResponse for Response {
    fn into_response(self) -> Response {
        self
    }
}

impl IntoResponse for Status {
    fn into_response(self) -> Response {
        Response::new(self)
    }
}

impl IntoResponse for () {
    fn into_response(self) -> Response {
        Response::new(Status::NO_CONTENT)
    }
}

impl IntoResponse for &'static str {
    fn into_response(self) -> Response {
        Response::text(Status::OK, self)
    }
}

impl IntoResponse for String {
    fn into_response(self) -> Response {
        Response::text(Status::OK, self)
    }
}

impl IntoResponse for Vec<u8> {
    fn into_response(self) -> Response {
        Response::bytes(Status::OK, self)
    }
}

impl IntoResponse for &'static [u8] {
    fn into_response(self) -> Response {
        Response::bytes(Status::OK, self.to_vec())
    }
}

impl IntoResponse for Html {
    fn into_response(self) -> Response {
        Response::html(Status::OK, self.0)
    }
}

#[cfg(feature = "json")]
impl<T: SerJson> IntoResponse for Json<T> {
    fn into_response(self) -> Response {
        Response::json(Status::OK, &self.0)
    }
}

impl<T: IntoResponse> IntoResponse for (Status, T) {
    fn into_response(self) -> Response {
        let mut resp = self.1.into_response();
        resp.status = self.0;
        resp
    }
}

impl<T: IntoResponse> IntoResponse for Option<T> {
    fn into_response(self) -> Response {
        match self {
            Some(value) => value.into_response(),
            None => Response::text(Status::NOT_FOUND, "not found"),
        }
    }
}

impl<T: IntoResponse, E: IntoResponse> IntoResponse for Result<T, E> {
    fn into_response(self) -> Response {
        match self {
            Ok(value) => value.into_response(),
            Err(err) => err.into_response(),
        }
    }
}

impl IntoResponse for Error {
    fn into_response(self) -> Response {
        let status = match &self {
            Error::Malformed { .. } | Error::Json { .. } | Error::Utf8 { .. } => {
                Status::BAD_REQUEST
            }
            Error::BodyTooLarge => Status::PAYLOAD_TOO_LARGE,
            Error::HeadersTooLarge => Status::REQUEST_HEADER_FIELDS_TOO_LARGE,
            _ => Status::INTERNAL_SERVER_ERROR,
        };
        Response::text(status, self.to_string())
    }
}
