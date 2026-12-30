//! An MCP server that wants a sign-in, and its sign-in server, on a real socket.

use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use url::Url;

use super::web::{Reply, Request, Web, plain, status};

/// How the sign-in server behaves.
#[derive(Clone)]
pub struct Manners {
    pub metadata: Value,
    /// Seconds an access token lasts.
    pub lasts: u64,
    /// Keep the MCP server from saying where to sign in.
    pub no_hint: bool,
    /// Letters after each token, because real ones are long.
    pub padding: usize,
    pub scope: &'static str,
}

impl Default for Manners {
    fn default() -> Self {
        Self { metadata: json!({}), lasts: 3600, no_hint: false, padding: 0, scope: "read" }
    }
}

#[derive(Default)]
pub struct Books {
    /// Code challenge and resource by code.
    pub codes: HashMap<String, (String, String)>,
    pub valid: HashSet<String>,
    pub refresh: HashSet<String>,
    pub count: usize,
    /// The MCP server wants this scope from now on.
    pub wants: Option<&'static str>,
    pub granted: HashMap<String, String>,
    /// Its descriptions are gone for a while.
    pub away: bool,
}

/// An MCP server at `/mcp` that wants a token, and its sign-in server, in one.
pub struct Office {
    pub web: Web,
    pub books: Arc<Mutex<Books>>,
}

impl Office {
    pub async fn new(manners: Manners) -> Self {
        let books: Arc<Mutex<Books>> = Arc::default();
        let shared = books.clone();
        let base = Arc::new(Mutex::new(String::new()));
        let own = base.clone();
        let web = Web::new(move |request| {
            answer(request, &own.lock().unwrap(), &manners, &mut shared.lock().unwrap())
        });
        let web = web.await;
        *base.lock().unwrap() = web.url("");
        Self { web, books }
    }

    pub fn entry(&self) -> Value {
        json!({"type": "http", "url": self.web.url("/mcp")})
    }

    /// What a browser does with the page: sign in, and get sent back with a code.
    pub fn visit(&self, page: &str) -> Url {
        let page = Url::parse(page).unwrap();
        let query: HashMap<String, String> = page.query_pairs().into_owned().collect();
        assert_eq!(query["code_challenge_method"], "S256");
        assert_eq!(query["response_type"], "code");
        let mut books = self.books.lock().unwrap();
        books.count += 1;
        let code = format!("code{}", books.count);
        books.codes.insert(code.clone(), (query["code_challenge"].clone(), query["resource"].clone()));
        books.granted.insert(code.clone(), query.get("scope").cloned().unwrap_or_default());
        let mut back = Url::parse(&query["redirect_uri"]).unwrap();
        back.query_pairs_mut().append_pair("code", &code).append_pair("state", &query["state"]);
        back
    }

    pub fn tokens(&self) -> Vec<Request> {
        self.web.seen().into_iter().filter(|request| request.path == "/token").collect()
    }
}

fn answer(request: &Request, base: &str, manners: &Manners, books: &mut Books) -> Reply {
    let form = request.form();
    let new_token = |books: &mut Books, scope: &str| {
        books.count += 1;
        let end = "x".repeat(manners.padding);
        let (access, refresh) =
            (format!("access{}{end}", books.count), format!("refresh{}{end}", books.count));
        books.valid.insert(access.clone());
        books.refresh.insert(refresh.clone());
        books.granted.insert(access.clone(), scope.to_owned());
        Reply::Json(json!({"access_token": access, "refresh_token": refresh, "token_type": "Bearer",
                           "expires_in": manners.lasts, "scope": scope}))
    };
    let refuse = |error: &str| {
        Reply::Status(
            400,
            vec![("content-type", "application/json".into())],
            json!({"error": error}).to_string(),
        )
    };
    match request.path.as_str() {
        "/mcp" => {
            let token = request.header("authorization").strip_prefix("Bearer ").unwrap_or_default();
            if !books.valid.contains(token) {
                let hint = format!(
                    "Bearer resource_metadata=\"{base}/.well-known/oauth-protected-resource/mcp\", scope=\"{}\"",
                    manners.scope
                );
                let headers = if manners.no_hint { vec![] } else { vec![("www-authenticate", hint)] };
                return Reply::Status(401, headers, String::new());
            }
            match books.wants {
                Some(scope)
                    if request.json()["method"] == "tools/call" && !books.granted[token].contains(scope) =>
                {
                    let hint = format!("Bearer error=\"insufficient_scope\", scope=\"{scope}\"");
                    Reply::Status(403, vec![("www-authenticate", hint)], String::new())
                }
                _ => plain(request),
            }
        }
        path if books.away && path.contains(".well-known") => status(404),
        "/.well-known/oauth-protected-resource/mcp" => {
            Reply::Json(json!({"resource": format!("{base}/mcp"), "authorization_servers": [base]}))
        }
        "/.well-known/oauth-authorization-server" => {
            let mut metadata = json!({
                "issuer": base, "authorization_endpoint": format!("{base}/authorize"),
                "token_endpoint": format!("{base}/token"), "registration_endpoint": format!("{base}/register"),
                "revocation_endpoint": format!("{base}/revoke"),
                "response_types_supported": ["code"], "code_challenge_methods_supported": ["S256"]
            });
            for (key, value) in manners.metadata.as_object().unwrap() {
                metadata[key] = value.clone();
            }
            Reply::Json(metadata)
        }
        "/register" => Reply::Json(json!({"client_id": "registered", "client_secret": "s3cret",
                                          "redirect_uris": request.json()["redirect_uris"]})),
        "/token" if form["grant_type"] == "refresh_token" => {
            // Works once, as good servers have it.
            if !books.refresh.remove(&form["refresh_token"]) {
                return refuse("invalid_grant");
            }
            new_token(books, "read")
        }
        "/token" => {
            let Some((challenge, resource)) = books.codes.remove(&form["code"]) else {
                return refuse("invalid_grant");
            };
            let verifier = form.get("code_verifier").map(String::as_str).unwrap_or_default();
            let proof = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier));
            if proof != challenge || form.get("resource") != Some(&resource) {
                return refuse("invalid_grant");
            }
            let scope = books.granted[&form["code"]].clone();
            new_token(books, &scope)
        }
        "/revoke" => status(200),
        _ => status(404),
    }
}
