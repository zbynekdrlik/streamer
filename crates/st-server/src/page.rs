//! The page for a browser. Its files are made by Trunk (`crates/st-ui`) and are a part of the program, so that the page
//! and the server are always of one version.

use std::borrow::Cow;

use axum::Router;
use axum::http::header::{CACHE_CONTROL, CONTENT_SECURITY_POLICY, CONTENT_TYPE};
use axum::http::{HeaderName, Method, Uri};
use axum::response::{IntoResponse, Redirect};
use wstack_state::Refused;

/// The description of the API, for people.
const DOCS: &str = "/api/v1/docs";
/// A foreign page could lay ours under something else that people click on.
const OWN_FRAMES: [(HeaderName, &str); 1] = [(CONTENT_SECURITY_POLICY, "frame-ancestors 'self'")];

/// Gives a file of the page by its name.
type Files = fn(&str) -> Option<Cow<'static, [u8]>>;

/// The page that this program was built with.
#[cfg(feature = "ui")]
fn built_in() -> Option<Files> {
    #[derive(rust_embed::Embed)]
    #[folder = "../st-ui/dist"]
    struct Built;
    Some(|name| Built::get(name).map(|file| file.data))
}

#[cfg(not(feature = "ui"))]
fn built_in() -> Option<Files> {
    None
}

/// Answers what no other address does.
pub(crate) fn routes() -> Router {
    of(built_in())
}

/// Without a page its place leads to the description of the API.
fn of(files: Option<Files>) -> Router {
    let answer = move |method: Method, uri: Uri| async move {
        let name = match uri.path() {
            "/" => "index.html",
            path => path.trim_start_matches('/'),
        };
        let is_read = method == Method::GET || method == Method::HEAD;
        match files.and_then(|files| files(name)) {
            Some(file) if is_read => {
                let headers = [(CONTENT_TYPE, kind(name)), (CACHE_CONTROL, keep(name))];
                (OWN_FRAMES, headers, file.into_owned()).into_response()
            }
            None if is_read && uri.path() == "/" => Redirect::temporary(DOCS).into_response(),
            _ => Refused::not_found("nothing is at this address").into_response(),
        }
    };
    Router::new().fallback(answer)
}

fn kind(name: &str) -> &'static str {
    match name.rsplit('.').next() {
        Some("html") => "text/html; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("js") => "text/javascript; charset=utf-8",
        // Without it the code would not be read while it comes.
        Some("wasm") => "application/wasm",
        Some("svg") => "image/svg+xml",
        _ => "application/octet-stream",
    }
}

/// How long a browser keeps the file. Trunk puts a sum of the content into the names of the code and of the look, so
/// another content has another name. The others say which version of the page it is.
fn keep(name: &str) -> &'static str {
    let start = name.rsplit_once('.').map_or(name, |(start, _)| start);
    let sum = start.trim_end_matches("_bg").rsplit('-').next().unwrap_or_default();
    match sum.len() == 16 && sum.chars().all(|c| c.is_ascii_hexdigit()) {
        true => "public, max-age=31536000, immutable",
        false => "no-cache",
    }
}

#[cfg(test)]
mod tests {
    use axum::body::{Body, to_bytes};
    use axum::http::{Request, StatusCode};
    use tower::ServiceExt;

    use super::*;

    const PAGE: Files = |name| {
        let files = ["index.html", "st-ui-0123456789abcdef_bg.wasm", "icon.svg"];
        files.contains(&name).then(|| Cow::Owned(name.as_bytes().to_vec()))
    };

    /// The answer: its state, what it is, how long it is kept, and the content.
    async fn ask(files: Option<Files>, method: &str, path: &str) -> (StatusCode, [String; 3], String) {
        let ask = Request::builder().method(method).uri(path).body(Body::empty()).unwrap();
        let answer = of(files).oneshot(ask).await.unwrap();
        let header = |name| answer.headers().get(name).map_or("", |it| it.to_str().unwrap()).to_owned();
        let headers = [CONTENT_TYPE, CACHE_CONTROL, CONTENT_SECURITY_POLICY].map(header);
        let status = answer.status();
        let body = to_bytes(answer.into_body(), usize::MAX).await.unwrap();
        (status, headers, String::from_utf8(body.to_vec()).unwrap())
    }

    #[tokio::test]
    async fn each_file_says_what_it_is_and_how_long_it_holds() {
        const FRAMES: &str = "frame-ancestors 'self'";
        const LONG: &str = "public, max-age=31536000, immutable";
        for (path, name, kind, keep) in [
            ("/", "index.html", "text/html; charset=utf-8", "no-cache"),
            ("/index.html", "index.html", "text/html; charset=utf-8", "no-cache"),
            ("/icon.svg", "icon.svg", "image/svg+xml", "no-cache"),
            ("/st-ui-0123456789abcdef_bg.wasm", "st-ui-0123456789abcdef_bg.wasm", "application/wasm", LONG),
        ] {
            let headers = [kind, keep, FRAMES].map(String::from);
            assert_eq!(ask(Some(PAGE), "GET", path).await, (StatusCode::OK, headers, name.into()), "{path}");
        }
        assert_eq!(kind("a.css"), "text/css; charset=utf-8");
        assert_eq!(kind("a.js"), "text/javascript; charset=utf-8");
        assert_eq!(kind("a"), "application/octet-stream");
        assert_eq!(keep("st-ui-0123456789abcdeg.js"), "no-cache");
        assert_eq!(keep("st-ui-0123456789abcde.js"), "no-cache");
    }

    #[tokio::test]
    async fn what_is_not_there_is_refused() {
        for (method, path) in [("GET", "/nothing"), ("POST", "/"), ("DELETE", "/icon.svg")] {
            let (status, [kind, ..], _) = ask(Some(PAGE), method, path).await;
            assert_eq!((status, &*kind), (StatusCode::NOT_FOUND, "application/json"), "{method} {path}");
        }
        assert_eq!(ask(Some(PAGE), "HEAD", "/").await.0, StatusCode::OK);
    }

    #[tokio::test]
    async fn without_a_page_its_place_leads_to_the_description() {
        assert_eq!(ask(None, "GET", "/").await.0, StatusCode::TEMPORARY_REDIRECT);
        assert_eq!(ask(None, "HEAD", "/").await.0, StatusCode::TEMPORARY_REDIRECT);
        assert_eq!(ask(None, "POST", "/").await.0, StatusCode::NOT_FOUND);
        assert_eq!(ask(None, "GET", "/index.html").await.0, StatusCode::NOT_FOUND);
    }

    /// With and without a page in this program.
    #[tokio::test]
    async fn an_unknown_address_is_refused_as_the_rest_of_the_api_does_it() {
        let ask = Request::builder().uri("/api/nothing").body(Body::empty()).unwrap();
        let answer = routes().oneshot(ask).await.unwrap();
        assert_eq!(answer.status(), StatusCode::NOT_FOUND);
        assert_eq!(answer.headers()[CONTENT_TYPE], "application/json");
    }
}
