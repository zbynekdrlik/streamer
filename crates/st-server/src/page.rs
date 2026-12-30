//! The page for a browser. Its files are made by Trunk (`crates/st-ui`) and are a part of the program, so that the page
//! and the server are always of one version.

use axum::Router;
use axum::extract::Request;
use axum::http::Method;
use axum::response::{IntoResponse, Redirect};
use wstack_page::Files;
use wstack_state::Refused;

/// The description of the API, for people.
const DOCS: &str = "/api/v1/docs";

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
    let answer = async move |request: Request| {
        let is_read = [Method::GET, Method::HEAD].contains(request.method());
        let answer = match files {
            Some(files) => wstack_page::answer(files, &request),
            None if is_read && request.uri().path() == "/" => Some(Redirect::temporary(DOCS).into_response()),
            None => None,
        };
        answer.unwrap_or_else(|| Refused::not_found("nothing is at this address").into_response())
    };
    Router::new().fallback(answer)
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::StatusCode;
    use axum::http::header::CONTENT_TYPE;
    use tower::ServiceExt;

    use super::*;

    const PAGE: Files = |name| (name == "index.html").then(|| b"the page".as_slice().into());

    /// The answer: its state and what it is.
    async fn ask(files: Option<Files>, method: &str, path: &str) -> (StatusCode, String) {
        let ask = Request::builder().method(method).uri(path).body(Body::empty()).unwrap();
        let answer = of(files).oneshot(ask).await.unwrap();
        let kind = answer.headers().get(CONTENT_TYPE).map_or("", |it| it.to_str().unwrap());
        (answer.status(), kind.into())
    }

    #[tokio::test]
    async fn the_page_is_at_the_root_and_the_rest_is_refused_as_json() {
        let page = (StatusCode::OK, "text/html; charset=utf-8".to_owned());
        assert_eq!(ask(Some(PAGE), "GET", "/").await, page);
        assert_eq!(ask(Some(PAGE), "HEAD", "/index.html").await, page);
        for (method, path) in [("GET", "/nothing"), ("POST", "/"), ("DELETE", "/index.html")] {
            let refused = (StatusCode::NOT_FOUND, "application/json".to_owned());
            assert_eq!(ask(Some(PAGE), method, path).await, refused, "{method} {path}");
        }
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
