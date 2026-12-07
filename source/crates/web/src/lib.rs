//! The web face: khor's own GUI, served to whatever browser opens this
//! machine's address. A phone, somebody else's laptop, a tablet on the
//! sofa — one address, the whole mesh (docs/KHOR.md 一张网,无中心).
//!
//! It is the same frontend the desktop app ships and the same backend
//! functions it calls ([`khor_gui_core::api`]); what this crate adds is
//! the part a LAN listener needs and an app inside a webview does not:
//! bytes for the page, a key on the door, and workers so two faces do
//! not queue behind each other.
//!
//! # What it deliberately is not
//!
//! **No TLS and nothing on the public internet.** Both are on the
//! ledger, unbuilt on purpose: this face is for the network the machine
//! is already on. Exposing it beyond that is a different product with a
//! different threat model, and half of it — a certificate for an
//! address that is a private IP — cannot be done honestly anyway.
//!
//! **No CORS headers, ever.** The page and the data come from the same
//! origin, so none are needed, and their absence is load-bearing: a
//! foreign page that somehow obtained a key still cannot read a reply,
//! because the browser will not hand it across origins. The dev bridge
//! sends `Access-Control-Allow-Origin: *` and is loopback-only for
//! exactly that reason.

mod http_transport;
mod json_request;
pub mod key;
mod response_body;
mod view_lifetime;

#[cfg(test)]
mod managed_cache_tests;

mod assets {
    include!(concat!(env!("OUT_DIR"), "/assets.rs"));
}

/// The embedded frontend's receipt, so a running app and a served page can
/// be compared with the archive before installation.
pub fn ui_revision() -> &'static str {
    assets::UI_REVISION
}

use khor_gui_core::AttachmentKind;
use std::io::Read;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};

use hyper::header::{self, HeaderValue};
use hyper::http::request::Parts;
use hyper::{Response, StatusCode};
use response_body::{ReplyBody, ResponseBody};
use tokio::sync::OwnedSemaphorePermit;

use khor_catalog::msg;
use khor_node::{Node, face::WebStatus};

/// Where the face listens unless `KHOR_WEB_PORT` says otherwise.
///
/// **The number itself lives in `khor_node::face`**, and the reason is
/// the dependency graph rather than a preference: `khor doctor` has to
/// probe this port, `khor_web` depends on `khor_node`, so a doctor that
/// asked this crate would be a cycle. It is an installation fact — like
/// the store's own path — rather than a fact about the server that binds
/// it, so it sits with the other installation facts and is re-exported
/// here, where every caller already looks for it.
pub use khor_node::face::WEB_DEFAULT_PORT as DEFAULT_PORT;

/// A face that is listening.
pub struct Face {
    /// Where it actually bound — the port a link must name.
    pub addr: SocketAddr,
}

pub use khor_node::face::{answers_at, best_address, link, reachable_address};

/// Start a test or standalone listener on all IPv4 interfaces.
pub fn listen(root: PathBuf, port: u16) -> Result<Face, String> {
    listen_impl(root, ([0, 0, 0, 0], port).into(), None)
}

/// Start Web through the machine node's runtime and report the actual
/// outcome. The node and its local command endpoint stay up on a Web error.
pub fn start_resident_web(node: &Arc<Node>, runtime: &tokio::runtime::Handle) -> WebStatus {
    khor_gui_core::console::install(node);
    let started = match khor_node::face::configured_web_addr() {
        Ok(None) => return WebStatus::Disabled,
        Ok(Some(addr)) => listen_impl(node.root().to_path_buf(), addr, Some((runtime, node))),
        Err(error) => Err(error),
    };
    match started {
        Ok(face) => {
            eprintln!("{}", khor_catalog::cli::web_banner(face.addr));
            WebStatus::Listening { addr: face.addr }
        }
        Err(reason) => {
            eprintln!("{reason}");
            WebStatus::Unavailable { reason }
        }
    }
}

fn listen_impl(
    root: PathBuf,
    bind: SocketAddr,
    shared: Option<(&tokio::runtime::Handle, &Arc<Node>)>,
) -> Result<Face, String> {
    // Own the socket before minting a key. Start the HTTP accept loop
    // only after the key is available.
    let port = bind.port();
    let listener = std::net::TcpListener::bind(bind).map_err(|e| msg::web_cant_listen(port, e))?;
    let addr = listener
        .local_addr()
        .map_err(|e| msg::web_cant_listen(port, e))?;
    listener
        .set_nonblocking(true)
        .map_err(|e| msg::web_cant_listen(port, e))?;
    key::ensure(&root)?;
    let dispatch = match shared {
        Some((_, node)) => {
            http_transport::Dispatch::with_resident(root, node, addr.ip().is_loopback())
        }
        None => http_transport::Dispatch::new(root, None, addr.ip().is_loopback()),
    }
    .map_err(msg::runtime_wont_start)?;
    match shared {
        Some((runtime, _)) => {
            let _enter = runtime.enter();
            let listener = tokio::net::TcpListener::from_std(listener)
                .map_err(|e| msg::web_cant_listen(port, e))?;
            runtime.spawn(http_transport::serve(listener, dispatch));
        }
        None => {
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
                .map_err(msg::runtime_wont_start)?;
            let listener = {
                let _enter = runtime.enter();
                tokio::net::TcpListener::from_std(listener)
                    .map_err(|e| msg::web_cant_listen(port, e))?
            };
            std::thread::Builder::new()
                .name("khor-web".into())
                .spawn(move || runtime.block_on(http_transport::serve(listener, dispatch)))
                .map_err(msg::runtime_wont_start)?;
        }
    }
    Ok(Face { addr })
}

struct Reply {
    code: u16,
    kind: &'static str,
    body: ReplyBody,
    /// A key to remember (记住一次批): set exactly when a page load
    /// presented a valid `?k=`, so the browser holds the credential and
    /// the next visit needs no query string.
    remember: Option<String>,
}

/// The credential cookie's name. The value is the key itself, verified
/// by the very same comparison as the query and header forms — a second
/// channel for one credential, never a second credential.
const COOKIE: &str = "khor_key";

impl Reply {
    fn refused(code: u16, sentence: String) -> Self {
        // Encoded as a JSON string because that is what the frontend's
        // one transport seam unwraps (`api.ts`); a bare sentence would
        // arrive wearing quotation marks.
        let body = serde_json::to_vec(&sentence).unwrap_or_else(|_| b"\"error\"".to_vec());
        Reply {
            code,
            kind: "application/json",
            body: body.into(),
            remember: None,
        }
    }

    /// The door shut in a browser's face: text a person reads, telling
    /// them where the key is handed out. HTML content type so the
    /// browser renders the sentence instead of downloading it.
    fn refused_page(sentence: &str) -> Self {
        let body = format!(
            "<!doctype html><meta charset=\"utf-8\"><body style=\"font-family:system-ui;display:grid;place-items:center;height:100dvh;margin:0\"><p style=\"max-width:36em;padding:1.5em\">{sentence}</p>"
        );
        Reply {
            code: 403,
            kind: "text/html; charset=utf-8",
            body: body.into_bytes().into(),
            remember: None,
        }
    }

    fn into_response(
        self,
        slot: Option<OwnedSemaphorePermit>,
        close: bool,
    ) -> Response<ResponseBody> {
        let mut response = Response::new(self.body.into_http(slot));
        *response.status_mut() = StatusCode::from_u16(self.code).expect("a Web status code");
        let headers = response.headers_mut();
        headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(self.kind));
        if close {
            headers.insert(header::CONNECTION, HeaderValue::from_static("close"));
        }
        if self.code == 503 {
            headers.insert(header::RETRY_AFTER, HeaderValue::from_static("1"));
        }
        // **The key rides in the URL for exactly one page load**, and
        // an address bar is a thing browsers hand onward. This stops
        // the obvious leg of that: any link the face paints — and it
        // paints links an agent wrote — would otherwise carry the key
        // to a stranger's access log in the `Referer`.
        headers.insert(
            header::REFERRER_POLICY,
            HeaderValue::from_static("no-referrer"),
        );
        headers.insert("x-khor-ui", HeaderValue::from_static(ui_revision()));
        if let Some(key) = &self.remember {
            // HttpOnly: the page's own scripts keep their existing
            // channels (localStorage + Authorization) and never need to
            // read this; a cookie no script can read is one script
            // injection cannot steal. SameSite=Strict: the cookie only
            // travels on same-site requests, one more wall in front of
            // the rebinding shapes `check_host` stops. Max-Age a year:
            // "remember once" has to actually remember, and `khor web
            // --new` revokes every copy at any moment by changing what
            // the cookie is compared against. No `Secure` — this face
            // is deliberately plain HTTP on the LAN (module head).
            headers.insert(
                header::SET_COOKIE,
                HeaderValue::from_str(&format!(
                    "{COOKIE}={key}; Path=/; SameSite=Strict; HttpOnly; Max-Age=31536000"
                ))
                .expect("a cookie with a hex key"),
            );
        }
        response
    }
}

#[cfg(test)]
fn answer(
    rt: &tokio::runtime::Handle,
    root: &Path,
    resident: Option<&Weak<Node>>,
    loopback: bool,
    views: &view_lifetime::Views,
    req: &Parts,
    body: &mut dyn Read,
) -> Reply {
    answer_managed(rt, root, resident, None, loopback, views, req, body)
}

fn selected_node(
    client: Option<&khor_gui_core::client::Client>,
    resident: Option<&Weak<Node>>,
) -> Result<Option<Arc<Node>>, String> {
    match client {
        Some(client) => client
            .node()?
            .map(Some)
            .ok_or_else(|| khor_catalog::msg::app_node_stopped().to_owned()),
        None => resident
            .map(|node| {
                node.upgrade()
                    .ok_or_else(|| "machine node stopped".to_owned())
            })
            .transpose(),
    }
}

fn answer_managed(
    rt: &tokio::runtime::Handle,
    root: &Path,
    resident: Option<&Weak<Node>>,
    client: Option<&khor_gui_core::client::Client>,
    loopback: bool,
    views: &view_lifetime::Views,
    req: &Parts,
    body: &mut dyn Read,
) -> Reply {
    let host = header_of(req, "host").unwrap_or_default();
    if let Err(sentence) = check_host(&host) {
        return Reply::refused(403, sentence);
    }
    let path = req.uri.path();
    let query = req.uri.query().unwrap_or("");
    match path.strip_prefix("/api/") {
        // The page sits behind the key too (记住一次批). Three doors,
        // one lock: a valid `?k=` serves the page AND plants the
        // cookie (so the next visit needs no query string); a valid
        // cookie or Bearer serves it bare; nothing valid gets a
        // sentence a person can act on — not a blank app that loads
        // and then starves, which is what "public page, locked data"
        // used to hand a keyless visitor.
        None => {
            let fresh = query_key(query)
                .filter(|k| matches!(key::read(root), Ok(Some(real)) if key::matches(k, &real)));
            if fresh.is_none() && check_key(req, root).is_err() {
                return Reply::refused_page(msg::web_door_shut());
            }
            let mut reply = page(path);
            reply.remember = fresh;
            reply
        }
        Some(cmd) => {
            // Every /api/ door wears every lock — the upload included:
            // it writes this machine's disk, which is more reason for
            // the key, not less (docs/NET.md 网页脸的暴露面, one rule
            // relaxed nowhere).
            if let Err(sentence) = check_origin(req, &host) {
                return Reply::refused(403, sentence);
            }
            let credential = match check_key(req, root) {
                Ok(key) => key,
                Err(sentence) => return Reply::refused(401, sentence),
            };
            if cmd == "_runtime_resources" {
                let Some(node) = loopback
                    .then(|| selected_node(client, resident).ok().flatten())
                    .flatten()
                else {
                    return Reply::refused(404, "runtime diagnostics are unavailable".into());
                };
                if req.method != hyper::Method::GET {
                    return Reply::refused(405, "runtime diagnostics require GET".into());
                }
                use khor_gui_core::{AttachmentKind, attachment_counts};
                return Reply {
                    code: 200,
                    kind: "application/json",
                    body: serde_json::json!({
                        "tasks": rt.metrics().num_alive_tasks(),
                        "node": node.runtime_activity(),
                        "terminal": attachment_counts(AttachmentKind::Terminal),
                        "chat": attachment_counts(AttachmentKind::Chat),
                    })
                    .to_string()
                    .into_bytes()
                    .into(),
                    remember: None,
                };
            }
            if http_transport::raw_upload(cmd)
                && header_of(req, "content-length")
                    .and_then(|length| length.parse::<u64>().ok())
                    .is_some_and(|length| length > khor_gui_core::UPLOAD_CAP_BYTES)
            {
                return Reply::refused(
                    413,
                    msg::upload_too_big(khor_gui_core::UPLOAD_CAP_BYTES >> 20),
                );
            }
            // The raw-bytes routes: a browser has no path to name, so
            // the file rides the body whole and the arguments ride the
            // query (a JSON envelope around a gigabyte would mean
            // base64ing it through memory). Streamed to disk with the
            // cap enforced mid-stream (`khor_gui_core::stage_upload`).
            // A file for an agent conversation (round CHAT): the same
            // raw body, put on the machine the conversation runs on.
            if cmd == "chat_put" {
                let Some((id, lease, name)) = khor_gui_core::chat_put_args(query) else {
                    return Reply::refused(400, msg::upload_needs_machine_and_name().to_owned());
                };
                if let Err(why) = views.touch(&id, &lease, AttachmentKind::Chat, &credential) {
                    return Reply::refused(400, why);
                }
                let into = khor_gui_core::into_arg(query);
                let node = match selected_node(client, resident) {
                    Ok(node) => node,
                    Err(why) => return Reply::refused(400, why.into()),
                };
                let transfer = node
                    .as_deref()
                    .map(|node| khor_gui_core::term::ResidentTransfer::new(node, rt));
                return match khor_gui_core::chat::chat_put_in(
                    root, transfer, &id, &lease, &name, &into, body,
                ) {
                    Ok(path) => Reply {
                        code: 200,
                        kind: "application/json",
                        body: serde_json::to_vec(&path).unwrap_or_default().into(),
                        remember: None,
                    },
                    Err(sentence) => Reply::refused(400, sentence),
                };
            }
            // A picked file waiting here for a terminal's drop (item 60
            // part 3): the same raw body, staged where this machine's
            // node serves it.
            if cmd == "term_drop_stage_into" {
                let Some((folder, path)) = khor_gui_core::drop_stage_into_args(query) else {
                    return Reply::refused(
                        400,
                        "term_drop_stage_into needs folder and path".to_owned(),
                    );
                };
                return match khor_gui_core::term::term_drop_stage_into(root, &folder, &path, body) {
                    Ok(path) => Reply {
                        code: 200,
                        kind: "application/json",
                        body: serde_json::to_vec(&path).unwrap_or_default().into(),
                        remember: None,
                    },
                    Err(why) => Reply::refused(400, why),
                };
            }
            if cmd == "term_drop_stage" {
                let Some(name) = khor_gui_core::drop_stage_args(query) else {
                    return Reply::refused(
                        400,
                        "term_drop_stage needs a name query arg".to_owned(),
                    );
                };
                return match khor_gui_core::term::term_drop_stage(root, &name, body) {
                    Ok(path) => Reply {
                        code: 200,
                        kind: "application/json",
                        body: serde_json::to_vec(&path).unwrap_or_default().into(),
                        remember: None,
                    },
                    Err(sentence) => Reply::refused(400, sentence),
                };
            }
            // A file for the broadcast's composer, staged here and
            // answered by its path; the post that carries it is a JSON
            // command of its own (`post`).
            if cmd == "upload" {
                let Some(name) = khor_gui_core::upload_args(query) else {
                    return Reply::refused(400, msg::upload_needs_machine_and_name().to_owned());
                };
                return match khor_gui_core::stage_upload(root, &name, body) {
                    Ok(path) => Reply {
                        code: 200,
                        kind: "application/json",
                        body: serde_json::to_vec(&path).unwrap_or_default().into(),
                        remember: None,
                    },
                    Err(sentence) => Reply::refused(400, sentence),
                };
            }
            // Read only once the request is allowed to be here: a body
            // from somebody who has not shown a key is a body khor has
            // no reason to pull into memory.
            match json_request::dispatch(cmd, body, |args| {
                // The managed adapter keeps local cache requests independent
                // of Node readiness. Its other commands select exactly once.
                let node = if client.is_none() {
                    selected_node(None, resident)?
                } else {
                    None
                };
                let begin = if cmd == "attachment_begin" {
                    Some(
                        serde_json::from_value::<view_lifetime::Begin>(args.clone())
                            .map_err(|error| error.to_string())?,
                    )
                } else {
                    None
                };
                let kind = if cmd.starts_with("term_") {
                    Some(AttachmentKind::Terminal)
                } else if cmd.starts_with("chat_") {
                    Some(AttachmentKind::Chat)
                } else {
                    None
                };
                if let (Some(kind), Some(lease)) = (kind, args["lease"].as_str()) {
                    views.touch(
                        args["id"].as_str().unwrap_or_default(),
                        lease,
                        kind,
                        &credential,
                    )?;
                }
                let released = matches!(cmd, "term_leave" | "chat_leave")
                    .then(|| args["lease"].as_str().map(str::to_owned))
                    .flatten();
                if cmd == "read_text" {
                    let node = if client.is_some() {
                        selected_node(client, resident)?
                    } else {
                        node
                    };
                    let file = khor_gui_core::api::read_text_on(rt, root, node.as_ref(), &args)?;
                    return ReplyBody::json(&file);
                }
                let response = match client {
                    Some(client) => khor_gui_core::api::answer_resident_on(rt, client, cmd, args)?,
                    None => khor_gui_core::api::answer_on(rt, root, node.as_ref(), cmd, args)?,
                };
                if let Some(begin) = begin {
                    let lease =
                        serde_json::from_str(&response).map_err(|error| error.to_string())?;
                    views.track(lease, begin, credential)?;
                }
                if let Some(lease) = released {
                    views.forget(&lease);
                }
                Ok(response.into_bytes().into())
            }) {
                Ok(json) => Reply {
                    code: 200,
                    kind: "application/json",
                    body: json,
                    remember: None,
                },
                Err(error) => Reply::refused(error.code, error.message),
            }
        }
    }
}

/// One file out of the binary. `/` is the page; anything unnamed is a
/// 404 rather than the page, because this app has no client-side routes
/// — an unknown path is a mistake, and answering it with the shell
/// would make a typo look like a blank screen.
fn page(path: &str) -> Reply {
    let wanted = if path == "/" { "/index.html" } else { path };
    match assets::ASSETS.iter().find(|(p, _)| *p == wanted) {
        Some((p, bytes)) => Reply {
            code: 200,
            kind: content_type(p).unwrap_or("application/octet-stream"),
            body: bytes.to_vec().into(),
            remember: None,
        },
        None => Reply::refused(404, msg::web_no_such_page(path)),
    }
}

/// Media types for the bundled frontend and its PDF support files.
fn content_type(path: &str) -> Option<&'static str> {
    let name = path.rsplit('/').next()?;
    Some(match name.rsplit_once('.').map(|(_, ext)| ext) {
        Some("html") => "text/html; charset=utf-8",
        Some("js" | "mjs") => "text/javascript; charset=utf-8",
        Some("wasm") => "application/wasm",
        Some("css") => "text/css; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("json") => "application/json",
        Some("png") => "image/png",
        Some("woff2") => "font/woff2",
        // The terminal's symbols fallback (`apps/gui/src/assets/fonts`).
        Some("ttf") => "font/ttf",
        Some("ico") => "image/x-icon",
        // PDF.js fetches these CMaps, fonts and color profiles as bytes.
        Some("bcmap" | "pfb" | "icc") => "application/octet-stream",
        Some("md") => "text/plain; charset=utf-8",
        None if name == "LICENSE" || name.starts_with("LICENSE_") => "text/plain; charset=utf-8",
        _ => return None,
    })
}

/// **The lock against DNS rebinding.**
///
/// The attack: a page at `evil.com` whose name resolves, on the second
/// look, to this machine's LAN address. The browser then treats that
/// page as same-origin with the face and can read every reply — but the
/// request it sends still says `Host: evil.com`, because that is the
/// name it was asked for.
///
/// So: a **name** is never acceptable, only an address. `localhost` and
/// `*.local` are the two exceptions and both are safe for the same
/// reason — neither is resolvable by anybody off this network, so
/// neither can be pointed at us by a stranger.
///
/// What it does not stop: somebody on this LAN, or another account on
/// this machine, who has the key. That is the key's job, and neither
/// lock covers the other's ground.
fn check_host(host: &str) -> Result<(), String> {
    let name = host
        .rsplit_once(':')
        .map_or(host, |(h, _)| h)
        .trim_matches(['[', ']']);
    let acceptable =
        name == "localhost" || name.ends_with(".local") || name.parse::<std::net::IpAddr>().is_ok();
    if acceptable {
        Ok(())
    } else {
        Err(msg::web_bad_host(name))
    }
}

/// Same origin or no origin. A browser sends `Origin` on every request
/// this frontend makes; a non-browser (curl, a script, the CLI) sends
/// none and is judged by the key alone.
fn check_origin(req: &Parts, host: &str) -> Result<(), String> {
    match header_of(req, "origin") {
        None => Ok(()),
        Some(origin) => {
            let ours = format!("http://{host}");
            if origin == ours {
                Ok(())
            } else {
                Err(msg::web_bad_origin(&origin))
            }
        }
    }
}

/// **The door.** Required from every address including loopback: the
/// machines this fleet includes are shared, and on a shared box
/// `127.0.0.1` is not a boundary — it is a hallway.
///
/// The credential may arrive as a Bearer header (the page's scripts) or
/// as the remembered cookie (a bare visit, 记住一次批) — two channels,
/// one credential, one comparison. `khor web --new` revokes every
/// outstanding cookie by changing what both are compared against; the
/// cookie is never a second trust root, and it excuses nothing else:
/// Host and Origin are checked before this is ever asked.
fn check_key(req: &Parts, root: &Path) -> Result<String, String> {
    let real = match key::read(root)? {
        Some(k) => k,
        None => return Err(msg::web_no_key_yet().to_owned()),
    };
    let presented = header_of(req, "authorization")
        .and_then(|h| h.strip_prefix("Bearer ").map(str::to_owned))
        .or_else(|| cookie_key(req))
        .unwrap_or_default();
    if presented.is_empty() {
        return Err(msg::web_no_key().to_owned());
    }
    if key::matches(&presented, &real) {
        Ok(real)
    } else {
        Err(msg::web_wrong_key().to_owned())
    }
}

/// The remembered key out of the Cookie header, if one rode along.
fn cookie_key(req: &Parts) -> Option<String> {
    let jar = header_of(req, "cookie")?;
    jar.split(';').find_map(|pair| {
        let (name, value) = pair.trim().split_once('=')?;
        (name == COOKIE && !value.is_empty()).then(|| value.to_owned())
    })
}

/// The `k` off a page URL's query string — the form `khor web` prints.
/// Values are plain hex, so no decoding is owed.
fn query_key(query: &str) -> Option<String> {
    query.split('&').find_map(|pair| {
        let (name, value) = pair.split_once('=')?;
        (name == "k" && !value.is_empty()).then(|| value.to_owned())
    })
}

fn header_of(req: &Parts, name: &str) -> Option<String> {
    req.headers.get(name)?.to_str().ok().map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::{assets, check_host, content_type};

    /// **The face has a face.** An empty asset table compiles, serves
    /// 404 for everything, and reads exactly like a build that worked —
    /// the same shape as a finder that stopped matching and returned an
    /// empty set.
    #[test]
    fn the_frontend_really_got_embedded() {
        assert!(super::ui_revision().starts_with("khor-ui-assets:/assets/index-"));
        assert!(
            assets::ASSETS
                .iter()
                .any(|(p, _)| p.ends_with(".js") && super::ui_revision().contains(*p))
        );
        assert!(
            assets::ASSETS.iter().any(|(p, _)| *p == "/index.html"),
            "no /index.html in the embedded table: {:?}",
            assets::ASSETS.iter().map(|(p, _)| *p).collect::<Vec<_>>()
        );
        let (_, html) = assets::ASSETS
            .iter()
            .find(|(p, _)| *p == "/index.html")
            .unwrap();
        assert!(
            html.len() > 100,
            "index.html is {} bytes — that is not a page",
            html.len()
        );
        assert!(
            assets::ASSETS.iter().any(|(p, _)| p.ends_with(".js")),
            "a page with no script is a page with no app"
        );
    }

    /// Every embedded file is a kind this server can name. The default
    /// arm exists for safety, not as an answer: a `.woff` or a `.webp`
    /// arriving as `application/octet-stream` is a font a browser
    /// refuses to use and an image it will not draw.
    #[test]
    fn nothing_shipped_falls_through_to_the_default_type() {
        for (p, _) in assets::ASSETS {
            assert!(
                content_type(p).is_some(),
                "{p} has no content type — add its extension to `content_type`"
            );
        }
    }

    #[test]
    fn only_an_address_may_name_this_machine() {
        for good in [
            "192.168.1.7:5467",
            "10.0.0.2",
            "127.0.0.1:5467",
            "localhost:5467",
            "macmini.local:5467",
            "[::1]:5467",
        ] {
            assert!(check_host(good).is_ok(), "must accept {good}");
        }
        // The rebinding shape: a name that resolves here, arriving as
        // the name. Also the plain mistake of a reverse proxy nobody
        // configured.
        for bad in ["evil.example", "khor.example.com:5467", "attacker.io"] {
            assert!(check_host(bad).is_err(), "must refuse {bad}");
        }
    }
}

#[cfg(test)]
#[path = "http_input_tests.rs"]
mod http_input_tests;
