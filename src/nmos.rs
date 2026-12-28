//! The NMOS node (`mxl-nmos`, §3.1): one Device and `MIXER_INPUT_FLOWS` audio
//! receivers. The senders of published outputs are in [`crate::outputs`].

use std::path::PathBuf;

use mxl_nmos::{
    media_types, Cause, Device, Format, MxlDomain, Node, NodeImplementation, Receiver,
    ReceiverCaps, Role,
};
use serde_json::json;
use tokio::sync::mpsc::UnboundedSender;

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

/// `router` with the IS-05 `/constraints` of the senders: only their own domain and
/// flow id, as an activation with others is refused. (The crate names every domain.)
pub fn own_constraints(router: axum::Router, control: LoopCheck) -> axum::Router {
    use axum::extract::{Request, State};
    use axum::middleware::Next;
    use axum::response::Response;
    async fn answer(State(control): State<LoopCheck>, req: Request, next: Next) -> Response {
        let sender = req
            .uri()
            .path()
            .trim_end_matches('/')
            .strip_prefix("/x-nmos/connection/v1.2/single/senders/")
            .and_then(|p| p.strip_suffix("/constraints"))
            .and_then(|id| uuid::Uuid::parse_str(id).ok());
        let get = req.method() == axum::http::Method::GET;
        let mut response = next.run(req).await;
        if let (true, Some(id), Some(control)) = (get, sender, control.get()) {
            let ids = control
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .sender_ids(id);
            if let Some((domain, flow)) = ids {
                let body = json!([{
                    "mxl_domain_id": {"enum": [domain]},
                    "mxl_flow_id": {"enum": [flow]}
                }]);
                // The crate's headers (CORS) stay.
                response
                    .headers_mut()
                    .remove(axum::http::header::CONTENT_LENGTH);
                *response.body_mut() = body.to_string().into();
            }
        }
        response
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
    fn keys() {
        assert_eq!(receiver_key(0), "in-1");
        assert_eq!(input_index("in-16"), Some(15));
        assert_eq!(input_index("in-0"), None);
        assert_eq!(input_index("out-1"), None);
    }
}
