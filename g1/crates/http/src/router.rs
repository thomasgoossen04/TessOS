//! Route definitions, path pattern matching, and request dispatch.

use std::sync::Arc;

use crate::{Error, Method, Request, Response, StateMap, Status, url};

pub(crate) type HandlerFn = Arc<dyn Fn(&Request, &StateMap) -> Response + Send + Sync>;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Segment {
    Literal(String),
    Param(String),
    Tail(String),
}

#[derive(Debug, Clone)]
struct Pattern {
    segments: Vec<Segment>,
}

impl Pattern {
    fn parse(raw: &str) -> Result<Self, Error> {
        if !raw.starts_with('/') {
            return Err(Error::InvalidRoute {
                detail: format!("route `{raw}` must start with `/`"),
            });
        }
        let mut segments = Vec::new();
        let trimmed = raw.trim_start_matches('/');
        if trimmed.is_empty() {
            return Ok(Self { segments });
        }
        let parts: Vec<&str> = trimmed.split('/').collect();
        for (idx, part) in parts.iter().enumerate() {
            if let Some(inner) = part.strip_prefix('<') {
                let Some(name) = inner.strip_suffix('>') else {
                    return Err(Error::InvalidRoute {
                        detail: format!("unclosed parameter in `{raw}`"),
                    });
                };
                if let Some(tail_name) = name.strip_suffix("..") {
                    if tail_name.is_empty() {
                        return Err(Error::InvalidRoute {
                            detail: format!("empty tail parameter in `{raw}`"),
                        });
                    }
                    if idx + 1 != parts.len() {
                        return Err(Error::InvalidRoute {
                            detail: format!("tail parameter `<{name}>` must be last in `{raw}`"),
                        });
                    }
                    segments.push(Segment::Tail(tail_name.to_string()));
                } else {
                    if name.is_empty() {
                        return Err(Error::InvalidRoute {
                            detail: format!("empty parameter in `{raw}`"),
                        });
                    }
                    segments.push(Segment::Param(name.to_string()));
                }
            } else {
                segments.push(Segment::Literal((*part).to_string()));
            }
        }
        Ok(Self { segments })
    }

    fn matches(&self, path: &str) -> Option<Vec<(String, String)>> {
        let trimmed = path.trim_start_matches('/');
        let parts: Vec<&str> = if trimmed.is_empty() {
            Vec::new()
        } else {
            trimmed.split('/').collect()
        };
        let mut params = Vec::new();
        let mut i = 0;
        for seg in &self.segments {
            match seg {
                Segment::Literal(lit) => {
                    if parts.get(i).copied() != Some(lit.as_str()) {
                        return None;
                    }
                    i += 1;
                }
                Segment::Param(name) => {
                    let raw = *parts.get(i)?;
                    if raw.is_empty() {
                        return None;
                    }
                    let decoded = url::percent_decode(raw).ok()?;
                    params.push((name.clone(), decoded));
                    i += 1;
                }
                Segment::Tail(name) => {
                    let rest = parts[i..].join("/");
                    let decoded = url::percent_decode(&rest).ok()?;
                    params.push((name.clone(), decoded));
                    return Some(params);
                }
            }
        }
        if i == parts.len() { Some(params) } else { None }
    }
}

/// A single `(method, path, handler)` registration.
#[derive(Clone)]
pub struct Route {
    pub method: Method,
    pub path: String,
    handler: HandlerFn,
}

impl Route {
    pub fn new(
        method: Method,
        path: impl Into<String>,
        handler: impl Fn(&Request, &StateMap) -> Response + Send + Sync + 'static,
    ) -> Self {
        Self {
            method,
            path: path.into(),
            handler: Arc::new(handler),
        }
    }

    fn with_prefix(mut self, base: &str) -> Self {
        let base = base.trim_end_matches('/');
        if !base.is_empty() && base != "/" {
            if self.path == "/" {
                self.path = base.to_string();
            } else {
                self.path = format!("{base}{}", self.path);
            }
        }
        self
    }
}

struct CompiledRoute {
    method: Method,
    pattern: Pattern,
    handler: HandlerFn,
}

/// Collection of routes and managed state for an HTTP server.
#[derive(Default)]
pub struct Router {
    routes: Vec<CompiledRoute>,
    state: StateMap,
}

impl Router {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a shared value accessible via [`State<T>`](crate::State) in handlers.
    pub fn manage<T: Send + Sync + 'static>(&mut self, value: T) -> &mut Self {
        self.state.insert(value);
        self
    }

    /// Adds a single [`Route`]. Panics if the route pattern is invalid.
    pub fn route(&mut self, route: Route) -> &mut Self {
        self.try_route(route)
            .expect("route pattern must start with `/` and have valid `<param>` segments");
        self
    }

    /// Adds a single [`Route`], returning an error if its pattern is invalid.
    pub fn try_route(&mut self, route: Route) -> Result<&mut Self, Error> {
        let pattern = Pattern::parse(&route.path)?;
        self.routes.push(CompiledRoute {
            method: route.method,
            pattern,
            handler: route.handler,
        });
        Ok(self)
    }

    /// Mounts a list of routes under `base` (for example `"/api"` or `"/"`).
    pub fn mount(&mut self, base: &str, routes: Vec<Route>) -> &mut Self {
        for route in routes {
            self.route(route.with_prefix(base));
        }
        self
    }

    /// Adds a list of routes at `"/"`.
    pub fn routes(&mut self, routes: Vec<Route>) -> &mut Self {
        self.mount("/", routes)
    }

    pub fn get(
        &mut self,
        path: &str,
        handler: impl Fn(&Request, &StateMap) -> Response + Send + Sync + 'static,
    ) -> &mut Self {
        self.route(Route::new(Method::Get, path, handler))
    }

    pub fn post(
        &mut self,
        path: &str,
        handler: impl Fn(&Request, &StateMap) -> Response + Send + Sync + 'static,
    ) -> &mut Self {
        self.route(Route::new(Method::Post, path, handler))
    }

    pub fn put(
        &mut self,
        path: &str,
        handler: impl Fn(&Request, &StateMap) -> Response + Send + Sync + 'static,
    ) -> &mut Self {
        self.route(Route::new(Method::Put, path, handler))
    }

    pub fn patch(
        &mut self,
        path: &str,
        handler: impl Fn(&Request, &StateMap) -> Response + Send + Sync + 'static,
    ) -> &mut Self {
        self.route(Route::new(Method::Patch, path, handler))
    }

    pub fn delete(
        &mut self,
        path: &str,
        handler: impl Fn(&Request, &StateMap) -> Response + Send + Sync + 'static,
    ) -> &mut Self {
        self.route(Route::new(Method::Delete, path, handler))
    }

    /// Dispatches `req` against the registered routes.
    pub fn dispatch(&self, mut req: Request) -> Response {
        let mut path_matched = false;
        let mut allowed: Vec<&'static str> = Vec::new();
        for route in &self.routes {
            if let Some(params) = route.pattern.matches(&req.path) {
                path_matched = true;
                if route.method == req.method {
                    req.params = params;
                    return (route.handler)(&req, &self.state);
                }
                let m = route.method.as_str();
                if !allowed.contains(&m) {
                    allowed.push(m);
                }
            }
        }
        if path_matched {
            return Response::text(Status::METHOD_NOT_ALLOWED, "method not allowed")
                .header("allow", allowed.join(", "));
        }
        Response::text(Status::NOT_FOUND, "not found")
    }
}

#[cfg(test)]
mod tests {
    use super::Router;
    use crate::{Method, Request, Response, Status};

    #[test]
    fn matches_literal_param_and_tail_segments() {
        let mut router = Router::new();
        router.get("/", |_, _| Response::text(Status::OK, "root"));
        router.get("/users/<id>", |req, _| {
            Response::text(Status::OK, req.param("id").unwrap_or(""))
        });
        router.get("/files/<path..>", |req, _| {
            Response::text(Status::OK, req.param("path").unwrap_or(""))
        });

        assert_eq!(
            router.dispatch(Request::new(Method::Get, "/")).body,
            b"root"
        );
        assert_eq!(
            router.dispatch(Request::new(Method::Get, "/users/42")).body,
            b"42"
        );
        assert_eq!(
            router
                .dispatch(Request::new(Method::Get, "/files/a/b/c.txt"))
                .body,
            b"a/b/c.txt"
        );
        assert_eq!(
            router
                .dispatch(Request::new(Method::Get, "/missing"))
                .status,
            Status::NOT_FOUND
        );
        let not_allowed = router.dispatch(Request::new(Method::Post, "/users/42"));
        assert_eq!(not_allowed.status, Status::METHOD_NOT_ALLOWED);
        assert_eq!(not_allowed.headers.get("allow"), Some("GET"));
    }
}
