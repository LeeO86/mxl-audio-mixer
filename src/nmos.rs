//! The NMOS node (`mxl-nmos`, §3.1): one Device and `MIXER_INPUT_FLOWS` audio
//! receivers. The senders of published outputs are in [`crate::outputs`].

use std::path::PathBuf;

use mxl_nmos::{
    media_types, Cause, Device, Format, MxlDomain, Node, NodeImplementation, Receiver,
    ReceiverCaps, Role,
};
use serde_json::{json, Value};
use tokio::sync::mpsc::UnboundedSender;
use uuid::Uuid;

use std::net::IpAddr;
use std::sync::{Arc, Mutex};

use crate::config::Config;
use crate::inputs::{InputConfig, Route};
use crate::mxlio::domain;

pub const DEVICE_KEY: &str = "mixer";
pub const DEVICE_NAME: &str = "Audio Mixer";

/// A receiver activation for the input manager.
pub struct RouteRequest {
    pub index: usize,
    pub route: Option<Route>,
}

pub fn receiver_key(index: usize) -> String {
    format!("in-{}", index + 1)
}

pub fn input_index(key: &str) -> Option<usize> {
    key.strip_prefix("in-")?
        .parse::<usize>()
        .ok()?
        .checked_sub(1)
}

/// The receiver of an input (BCP-004-01 caps: float32, 1–64 channels, 48 kHz).
pub fn receiver(input: &InputConfig) -> Receiver {
    let mut r = Receiver::mxl(
        receiver_key(input.input - 1),
        DEVICE_KEY,
        Format::Audio,
        vec![media_types::AUDIO_FLOAT32.into()],
    );
    r.label = input.label.clone();
    r.description = format!("MXL audio input {}", input.input);
    r.caps = ReceiverCaps {
        media_types: vec![media_types::AUDIO_FLOAT32.into()],
        constraint_sets: vec![json!({
            "urn:x-nmos:cap:format:channel_count": {"minimum": 1, "maximum": 64},
            "urn:x-nmos:cap:format:sample_rate": {"enum": [{"numerator": 48000, "denominator": 1}]},
            "urn:x-nmos:cap:format:sample_depth": {"enum": [32]}
        })],
        version: None,
    };
    mxl_nmos::add_group_hint(&mut r.tags, &input.label, "Audio");
    r
}

/// The control side for the IS-05 loop check (D1), set once it exists.
pub type LoopCheck = Arc<std::sync::OnceLock<Arc<Mutex<crate::control::Control>>>>;

/// The last client that sent a change to the NMOS port, for the log of a sender that is
/// switched on or off: the activation itself does not say who sent it.
#[derive(Clone, Default)]
pub struct LastClient(Arc<Mutex<Option<IpAddr>>>);

impl LastClient {
    fn get(&self) -> Option<IpAddr> {
        *self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// `router`, noting the client of every PATCH and POST.
    pub fn watch(&self, router: axum::Router) -> axum::Router {
        let last = self.0.clone();
        router.layer(axum::middleware::from_fn(
            move |req: axum::extract::Request, next: axum::middleware::Next| {
                use axum::extract::ConnectInfo;
                use axum::http::Method;
                let client = req.extensions().get::<ConnectInfo<crate::conns::Client>>();
                if let (&Method::PATCH | &Method::POST, Some(c)) = (req.method(), client) {
                    *last.lock().unwrap_or_else(|e| e.into_inner()) = Some(c.0 .0.ip());
                }
                next.run(req)
            },
        ))
    }
}

/// Why a staging request asks for ids that are not the sender's `own` (domain, flow);
/// `null`, `"auto"` and no ids stand for its own (BCP-007-03).
fn foreign_ids(params: &Value, own: (Uuid, Uuid)) -> Option<String> {
    let leg = &params["transport_params"][0];
    [("mxl_domain_id", own.0), ("mxl_flow_id", own.1)]
        .into_iter()
        .find_map(|(name, own)| {
            let id = Uuid::parse_str(leg[name].as_str()?).ok()?;
            (id != own)
                .then(|| format!("{name} {id} is not in /constraints: this sender has {own}"))
        })
}

/// `router` with the ids of the senders fixed: `/constraints` names only their own
/// domain and flow (the crate names every domain), and a staging request with others
/// is refused with 400, single and bulk, before anything is staged.
pub fn own_ids(router: axum::Router, control: LoopCheck) -> axum::Router {
    use axum::body::{to_bytes, Body};
    use axum::extract::{Request, State};
    use axum::http::{header::CONTENT_LENGTH, Method, StatusCode};
    use axum::middleware::Next;
    use axum::response::{IntoResponse, Response};
    const LIMIT: usize = 2 << 20;

    // The crate's answer (its CORS headers stay) with another body.
    fn with_body(mut response: Response, body: &Value) -> Response {
        response.headers_mut().remove(CONTENT_LENGTH);
        *response.body_mut() = body.to_string().into();
        response
    }

    async fn answer(State(control): State<LoopCheck>, req: Request, next: Next) -> Response {
        let ids = |sender: &str| {
            let control = control.get()?.lock().unwrap_or_else(|e| e.into_inner());
            control.sender_ids(Uuid::parse_str(sender).ok()?)
        };
        // As the crate reads it: empty parts do not count ("v1.2//single/...").
        let path = req.uri().path().to_string();
        let path: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
        let ["x-nmos", "connection", "v1.2", path @ ..] = path.as_slice() else {
            return next.run(req).await;
        };
        let single = match path {
            ["single", "senders", sender, _] => Some(*sender),
            _ => None,
        };
        match (req.method(), path) {
            (&Method::GET, ["single", "senders", sender, "constraints"]) => {
                let own = ids(sender);
                let response = next.run(req).await;
                match own {
                    Some((domain, flow)) => with_body(
                        response,
                        &json!([{
                            "mxl_domain_id": {"enum": [domain]},
                            "mxl_flow_id": {"enum": [flow]}
                        }]),
                    ),
                    None => response,
                }
            }
            (&Method::PATCH, ["single", "senders", _, "staged"])
            | (&Method::POST, ["bulk", "senders"]) => {
                let (parts, body) = req.into_parts();
                let Ok(bytes) = to_bytes(body, LIMIT).await else {
                    return StatusCode::PAYLOAD_TOO_LARGE.into_response();
                };
                let mut body: Value = serde_json::from_slice(&bytes).unwrap_or_default();
                // A refused request goes on without its content: the crate answers 400
                // for it, and only the reason is put in here.
                let refused = json!({"refused": null});
                let mut why = Vec::new();
                if let Some(sender) = single {
                    if let Some(reason) = ids(sender).and_then(|own| foreign_ids(&body, own)) {
                        why.push((None, reason));
                        body = refused;
                    }
                } else {
                    for (i, entry) in body.as_array_mut().into_iter().flatten().enumerate() {
                        let own = entry["id"].as_str().and_then(ids);
                        if let Some(reason) = own.and_then(|own| foreign_ids(&entry["params"], own))
                        {
                            why.push((Some(i), reason));
                            entry["params"] = refused.clone();
                        }
                    }
                }
                if why.is_empty() {
                    return next.run(Request::from_parts(parts, bytes.into())).await;
                }
                let mut request = Request::from_parts(parts, Body::from(body.to_string()));
                request.headers_mut().remove(CONTENT_LENGTH);
                let mut response = next.run(request).await;
                let bytes = to_bytes(std::mem::take(response.body_mut()), usize::MAX).await;
                let mut body: Value =
                    serde_json::from_slice(&bytes.unwrap_or_default()).unwrap_or_default();
                for (i, reason) in why {
                    match i {
                        Some(i) => body[i]["debug"] = json!(reason),
                        None => body["debug"] = json!(reason),
                    }
                }
                with_body(response, &body)
            }
            _ => next.run(req).await,
        }
    }
    router.layer(axum::middleware::from_fn_with_state(control, answer))
}

/// Build the node. Activations of receivers go to `routes`; the callback accepts
/// at once and never waits for media (§3.1). A sender is switched on or off before
/// the answer, so `/active` never shows a state that is not real.
pub fn build(
    config: &Config,
    inputs: &[InputConfig],
    routes: UnboundedSender<RouteRequest>,
    connections_path: PathBuf,
    loop_check: LoopCheck,
    clients: LastClient,
) -> Result<Node, mxl_nmos::Error> {
    let scan = config.scan_path.clone();
    let own = config.output_domain_dir.clone();
    let loop_check_saved = loop_check.clone();
    let implementation = NodeImplementation::new(move |activation| {
        let routes = routes.clone();
        let loop_check = loop_check.clone();
        let clients = clients.clone();
        Box::pin(async move {
            if let (Role::Sender, Some(control)) = (activation.role, loop_check.get()) {
                let client = match activation.cause {
                    Cause::Immediate | Cause::Bulk => clients.get().map(|ip| ip.to_string()),
                    _ => None,
                };
                let client = client.unwrap_or_else(|| format!("{:?}", activation.cause));
                return control
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .activate_sender(&activation, &client)
                    .map_err(mxl_nmos::Rejected);
            }
            if activation.role == Role::Receiver {
                if let Some(index) = input_index(&activation.key) {
                    // A route to an own output flow that carries this input would
                    // close a loop through MXL (D1): IS-05 answers 500 with why.
                    if let (true, Some(flow), Some(control)) = (
                        activation.master_enable,
                        activation.mxl_flow_id,
                        loop_check.get(),
                    ) {
                        let c = control.lock().unwrap_or_else(|e| e.into_inner());
                        if let Some(why) = c.own_loop(&c.mix, index + 1, flow) {
                            return Err(mxl_nmos::Rejected(why));
                        }
                    }
                    let route = match (
                        activation.master_enable,
                        activation.domain_path,
                        activation.mxl_flow_id,
                    ) {
                        (true, Some(domain), Some(flow)) => Some(Route {
                            domain,
                            domain_id: activation.mxl_domain_id,
                            flow,
                        }),
                        _ => None,
                    };
                    let _ = routes.send(RouteRequest { index, route });
                }
            }
            Ok(())
        })
    })
    .domains(move || {
        domain::scan(&scan, &own)
            .into_iter()
            .map(|d| MxlDomain {
                id: d.id,
                label: d.label,
                path: d.path,
            })
            .collect()
    })
    .on_connections_changed(move |all| {
        let all = match loop_check_saved.get() {
            Some(c) => c
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .correct_senders(),
            None => all,
        };
        if let Err(err) = crate::state::save_connections(&connections_path, &all) {
            tracing::error!("saving the IS-05 connections failed: {err}");
        }
    });
    let node = Node::new(config.nmos_settings(), implementation)?;
    node.insert_device(Device::new(DEVICE_KEY, DEVICE_NAME).description("MXL audio mixer"))?;
    for input in inputs {
        node.insert_receiver(receiver(input))?;
    }
    Ok(node)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sender_has_only_its_own_ids() {
        let own = (Uuid::from_u128(1), Uuid::from_u128(2));
        let why = |domain: Value, flow: Value| {
            let leg = json!({"mxl_domain_id": domain, "mxl_flow_id": flow});
            foreign_ids(&json!({"transport_params": [leg]}), own)
        };
        assert_eq!(foreign_ids(&json!({"master_enable": false}), own), None);
        assert_eq!(why(json!(null), json!("auto")), None);
        assert_eq!(
            why(json!(own.0), json!(own.1.to_string().to_uppercase())),
            None
        );
        assert!(why(json!(null), json!(own.0)).is_some());
        assert!(why(json!(own.1), json!(own.1)).is_some());
    }

    #[test]
    fn keys() {
        assert_eq!(receiver_key(0), "in-1");
        assert_eq!(input_index("in-16"), Some(15));
        assert_eq!(input_index("in-0"), None);
        assert_eq!(input_index("out-1"), None);
    }
}
