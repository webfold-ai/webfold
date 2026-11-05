//! Viewports: what each viewer of a Computer sees of its screen, who may resize the screen, and
//! how a touch viewer's input gets to the desktop.
//!
//! * A viewer starts with the Computer's **default view** (`viewport.default_view`), or with the one it
//!   asks for in the stream URL: `…/stream?token=…&crop=x,y,w,h&scale=50&rotate=90&fit=390x844`
//!   (`crop` in screen pixels, `scale` 10..=100 percent, `rotate` 0/90/180/270 clockwise, `fit` a
//!   box the result is shrunk into, never enlarged). Each is optional and they combine in that
//!   order: crop, shrink, fit, turn. The server builds exactly that framebuffer for that viewer
//!   and maps its pointer and touch input back to the real screen, so one phone-sized viewer and
//!   one full-size viewer of the same Computer do not affect each other.
//! * It can change its view later with the in-band `ViewRequest` message of the RFB extension
//!   (`computer_display::ext`), if `viewport.allow_view_requests` is on.
//! * An operator can read every viewer (`GET …/viewers`) and push a view to one
//!   (`PATCH …/viewers/{id}`, `{"view": {...}}` or `{"view": null}` to give it the default again).
//!   A viewer that has a view of its own keeps it when the default changes.
//! * A viewer's `SetDesktopSize` (noVNC's `resizeSession`) becomes a settings change made with
//!   that viewer's own token, so the scope, the resize policy, the lock, the rate limit and the
//!   audit all apply exactly as for the API.

use crate::app::{err, fetch, prelude, AppState, Peer};
use crate::settings::{authenticate, json_body, respond, Ledger};
use axum::extract::{Extension, Path, Request, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use computer_display::{DesktopControl, Rect, ResizeDenied, Rotation, ViewSpec};
use computer_session::{
    ApplyError, Computer, Field, Scope, SettingsCode, SettingsPatch, Val, Verified,
};
use serde_json::{json, Value};
use std::sync::Arc;
use tokio::sync::watch;

/// One open viewer.
pub struct ViewerSlot {
    /// Its id within the Computer.
    pub id: u64,
    /// The token it authenticated with (an id, never the token).
    pub token_id: String,
    /// That token's scope.
    pub scope: Scope,
    /// A view the viewer or an operator chose for it (`None`: it follows the default).
    pub own: Option<ViewSpec>,
    /// Carries its current view to its stream.
    pub tx: watch::Sender<ViewSpec>,
}

/// Removes the viewer when its stream ends.
pub struct ViewerGuard {
    state: Arc<AppState>,
    computer: String,
    /// The viewer's id.
    pub id: u64,
}

impl Drop for ViewerGuard {
    fn drop(&mut self) {
        let mut m = self
            .state
            .live
            .map
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        if let Some(e) = m.get_mut(&self.computer) {
            e.viewers.retain(|v| v.id != self.id);
        }
    }
}

/// Registers a viewer of `c`; returns its guard and the channel its stream follows.
pub fn register_viewer(
    state: &Arc<AppState>,
    c: &Computer,
    token: &Verified,
    own: Option<ViewSpec>,
) -> (ViewerGuard, watch::Receiver<ViewSpec>) {
    state.live.attach(c); // make sure the entry exists
    let default = c.settings().default_view();
    let (tx, rx) = watch::channel(own.unwrap_or(default));
    let mut m = state.live.map.lock().unwrap_or_else(|p| p.into_inner());
    let id = match m.get_mut(c.id().as_str()) {
        Some(e) => {
            let id = e.next_viewer;
            e.next_viewer += 1;
            e.viewers.push(ViewerSlot {
                id,
                token_id: token.id.clone(),
                scope: token.scope,
                own,
                tx,
            });
            id
        }
        None => 0,
    };
    (
        ViewerGuard {
            state: state.clone(),
            computer: c.id().as_str().to_string(),
            id,
        },
        rx,
    )
}

/// Notes that a viewer chose its own view (so a later change of the default leaves it alone).
pub fn note_own_view(state: &AppState, computer: &str, viewer: u64, spec: ViewSpec) {
    let mut m = state.live.map.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(v) = m
        .get_mut(computer)
        .and_then(|e| e.viewers.iter_mut().find(|v| v.id == viewer))
    {
        v.own = Some(spec);
        // The viewer's own stream already has it; keep the channel in step for readers.
        v.tx.send_replace(spec);
    }
}

// ---- the stream URL -------------------------------------------------------------------------

/// The view asked for in a stream URL's query, if any parameter is there. Unknown parameters
/// (the token) are not this function's business; a view parameter given twice, or a value that is
/// not plainly digits, commas and `x`, is an error.
pub fn view_from_query(raw: Option<&str>) -> Result<Option<ViewSpec>, &'static str> {
    let Some(raw) = raw else {
        return Ok(None);
    };
    let mut spec = ViewSpec::IDENTITY;
    let mut seen = [false; 4];
    let mut any = false;
    for pair in raw.split('&') {
        let Some((k, v)) = pair.split_once('=') else {
            continue;
        };
        let idx = match k {
            "crop" => 0,
            "scale" => 1,
            "rotate" => 2,
            "fit" => 3,
            _ => continue,
        };
        if seen[idx] {
            return Err("a view parameter is given twice");
        }
        seen[idx] = true;
        any = true;
        if v.len() > 32
            || !v
                .bytes()
                .all(|b| b.is_ascii_digit() || b == b',' || b == b'x')
        {
            return Err("a view parameter has an unexpected character");
        }
        let nums = |sep: char, n: usize| -> Result<Vec<u16>, &'static str> {
            let parts: Vec<&str> = v.split(sep).collect();
            if parts.len() != n {
                return Err("a view parameter has the wrong number of parts");
            }
            parts
                .iter()
                .map(|p| {
                    p.parse::<u16>()
                        .map_err(|_| "a view number is out of range")
                })
                .collect()
        };
        match idx {
            0 => {
                let n = nums(',', 4)?;
                spec.crop = Some(Rect {
                    x: n[0],
                    y: n[1],
                    w: n[2],
                    h: n[3],
                });
            }
            1 => spec.scale_percent = v.parse().map_err(|_| "a view number is out of range")?,
            2 => {
                let d: u16 = v.parse().map_err(|_| "a view number is out of range")?;
                spec.rotation = Rotation::from_degrees(u32::from(d))
                    .ok_or("rotate must be 0, 90, 180 or 270")?;
            }
            _ => {
                let n = nums('x', 2)?;
                spec.fit = Some((n[0], n[1]));
            }
        }
    }
    if !any {
        return Ok(None);
    }
    spec.validate().map_err(|e| e.0)?;
    Ok(Some(spec))
}

/// A view as JSON.
pub fn view_json(v: &ViewSpec) -> Value {
    json!({
        "crop": v.crop.map(|c| json!({"x": c.x, "y": c.y, "w": c.w, "h": c.h})),
        "scale_percent": v.scale_percent,
        "rotation": v.rotation.degrees(),
        "fit": v.fit.map(|(w, h)| json!({"w": w, "h": h})),
    })
}

/// A view from JSON: an object with any of `crop`, `scale_percent`, `rotation`, `fit` (the ones
/// left out are the screen's own), strictly typed.
pub fn view_from_json(v: &Value) -> Result<ViewSpec, &'static str> {
    let o = v.as_object().ok_or("a view is an object")?;
    let mut spec = ViewSpec::IDENTITY;
    let num = |v: &Value| -> Result<u16, &'static str> {
        v.as_u64()
            .and_then(|n| u16::try_from(n).ok())
            .ok_or("a view number must be a whole number up to 65535")
    };
    for (k, val) in o {
        match k.as_str() {
            "crop" if val.is_null() => {}
            "crop" => {
                let c = val.as_object().ok_or("crop is an object")?;
                if c.len() != 4 {
                    return Err("crop is exactly x, y, w, h");
                }
                let g = |k: &str| c.get(k).ok_or("crop is exactly x, y, w, h").and_then(num);
                spec.crop = Some(Rect {
                    x: g("x")?,
                    y: g("y")?,
                    w: g("w")?,
                    h: g("h")?,
                });
            }
            "scale_percent" => spec.scale_percent = num(val)?,
            "rotation" => {
                spec.rotation = Rotation::from_degrees(u32::from(num(val)?))
                    .ok_or("rotation must be 0, 90, 180 or 270")?;
            }
            "fit" if val.is_null() => {}
            "fit" => {
                let c = val.as_object().ok_or("fit is an object")?;
                if c.len() != 2 {
                    return Err("fit is exactly w, h");
                }
                let g = |k: &str| c.get(k).ok_or("fit is exactly w, h").and_then(num);
                spec.fit = Some((g("w")?, g("h")?));
            }
            _ => return Err("unknown view field"),
        }
    }
    spec.validate().map_err(|e| e.0)?;
    Ok(spec)
}

// ---- resizing on behalf of a viewer ----------------------------------------------------------

/// What a viewer's `SetDesktopSize` does: a settings change made with that viewer's token.
pub struct ViewerControl {
    state: Arc<AppState>,
    computer: Computer,
    token: Verified,
    ledger: Arc<Ledger>,
}

impl ViewerControl {
    /// Control for the viewer holding `token`.
    pub fn new(
        state: Arc<AppState>,
        computer: Computer,
        token: Verified,
        ledger: Arc<Ledger>,
    ) -> Self {
        Self {
            state,
            computer,
            token,
            ledger,
        }
    }
}

impl DesktopControl for ViewerControl {
    fn resize(&self, viewer: u64, width: u16, height: u16) -> Result<(), ResizeDenied> {
        let patch = SettingsPatch::default()
            .with(Field::DisplayWidth, Val::U(u64::from(width)))
            .with(Field::DisplayHeight, Val::U(u64::from(height)));
        match self.computer.apply_settings(&self.token, &patch) {
            Ok(out) => {
                if out.plan.changes_geometry() {
                    self.ledger.bump(Some(viewer));
                    self.state.live.publish(&self.computer);
                }
                Ok(())
            }
            Err(ApplyError::Settings(e)) => Err(match e.code {
                SettingsCode::Forbidden
                | SettingsCode::SizeLocked
                | SettingsCode::Immutable
                | SettingsCode::Loosens
                | SettingsCode::Unsupported => ResizeDenied::Prohibited,
                _ => ResizeDenied::OutOfResources,
            }),
            Err(ApplyError::Computer(_)) => Err(ResizeDenied::Prohibited),
        }
    }

    fn last_resize(&self) -> (u64, Option<u64>) {
        self.ledger.get()
    }
}

// ---- the viewers API -------------------------------------------------------------------------

fn viewer_json(v: &ViewerSlot) -> Value {
    json!({
        "id": v.id,
        "scope": v.scope.as_str(),
        "token_id": v.token_id,
        "view": view_json(&v.tx.borrow()),
        "own_view": v.own.is_some(),
    })
}

/// `GET /v1/computers/{id}/viewers` (operator).
pub async fn list_viewers(
    State(state): State<Arc<AppState>>,
    Extension(peer): Extension<Peer>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let ctx = match prelude(&state, peer, &headers, false) {
        Ok(c) => c,
        Err(r) => return r,
    };
    let c = match fetch(&state, &ctx, &id) {
        Ok(c) => c,
        Err(r) => return r,
    };
    if let Err(r) = authenticate(&state, &c, &headers, &[Scope::Operator]) {
        return r;
    }
    let list: Vec<Value> = {
        let m = state.live.map.lock().unwrap_or_else(|p| p.into_inner());
        m.get(c.id().as_str())
            .map(|e| e.viewers.iter().map(viewer_json).collect())
            .unwrap_or_default()
    };
    respond(
        StatusCode::OK,
        &json!({ "viewers": list, "count": list.len() }),
    )
}

/// `PATCH /v1/computers/{id}/viewers/{viewer}` (operator): `{"view": {...}}` or `{"view": null}`.
pub async fn patch_viewer(
    State(state): State<Arc<AppState>>,
    Extension(peer): Extension<Peer>,
    headers: HeaderMap,
    Path((id, viewer)): Path<(String, String)>,
    req: Request,
) -> Response {
    let ctx = match prelude(&state, peer, &headers, false) {
        Ok(c) => c,
        Err(r) => return r,
    };
    let c = match fetch(&state, &ctx, &id) {
        Ok(c) => c,
        Err(r) => return r,
    };
    let by = match authenticate(&state, &c, &headers, &[Scope::Operator]) {
        Ok(v) => v,
        Err(r) => return r,
    };
    let Ok(vid) = viewer.parse::<u64>() else {
        return err(StatusCode::NOT_FOUND, "not_found");
    };
    let body = match json_body(&state, req.into_body()).await {
        Ok(b) => b,
        Err(r) => return r,
    };
    let (own, label) = match body.as_object().map(|o| (o.len(), o.get("view"))) {
        Some((1, Some(Value::Null))) => (None, "default".to_string()),
        Some((1, Some(v))) => match view_from_json(v) {
            Ok(s) => (
                Some(s),
                format!("{:?}", view_json(&s)).chars().take(120).collect(),
            ),
            Err(detail) => {
                return respond(
                    StatusCode::BAD_REQUEST,
                    &json!({"error": "bad_view", "detail": detail}),
                )
            }
        },
        _ => return err(StatusCode::BAD_REQUEST, "bad_json"),
    };
    let default = c.settings().default_view();
    let out = {
        let mut m = state.live.map.lock().unwrap_or_else(|p| p.into_inner());
        let Some(slot) = m
            .get_mut(c.id().as_str())
            .and_then(|e| e.viewers.iter_mut().find(|v| v.id == vid))
        else {
            return err(StatusCode::NOT_FOUND, "not_found");
        };
        slot.own = own;
        slot.tx.send_replace(own.unwrap_or(default));
        viewer_json(slot)
    };
    let c2 = c.clone();
    let note = format!("viewer {vid} view set to {label}");
    let audited = tokio::task::spawn_blocking(move || c2.audit_note(&by, &note)).await;
    if !matches!(audited, Ok(Ok(()))) {
        return err(StatusCode::SERVICE_UNAVAILABLE, "audit_unavailable");
    }
    respond(StatusCode::OK, &json!({ "viewer": out }))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn the_stream_url_view_is_parsed_strictly() {
        assert_eq!(view_from_query(None), Ok(None));
        assert_eq!(view_from_query(Some("token=abc")), Ok(None));
        let v = view_from_query(Some(
            "token=abc&crop=10,20,300,400&scale=50&rotate=90&fit=390x844",
        ))
        .unwrap()
        .unwrap();
        assert_eq!(
            v.crop,
            Some(Rect {
                x: 10,
                y: 20,
                w: 300,
                h: 400
            })
        );
        assert_eq!(
            (v.scale_percent, v.rotation, v.fit),
            (50, Rotation::R90, Some((390, 844)))
        );
        let only = view_from_query(Some("scale=25")).unwrap().unwrap();
        assert_eq!((only.scale_percent, only.crop), (25, None));
        for bad in [
            "crop=1,2,3",
            "crop=1,2,3,4,5",
            "crop=1,2,3,0",
            "crop=-1,2,3,4",
            "crop=65536,0,1,1",
            "crop=65535,0,5,5",
            "scale=0",
            "scale=9",
            "scale=101",
            "scale=50&scale=60",
            "scale=5%30",
            "scale=1e2",
            "rotate=45",
            "rotate=360",
            "fit=390",
            "fit=390x",
            "fit=8x800",
            "fit=390x844x1",
            "crop=",
            "scale=",
            "scale=99999999999999999999999999999999999",
        ] {
            assert!(view_from_query(Some(bad)).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_json_view_round_trips_and_is_strict() {
        let v = ViewSpec {
            crop: Some(Rect {
                x: 1,
                y: 2,
                w: 3,
                h: 4,
            }),
            scale_percent: 40,
            rotation: Rotation::R270,
            fit: Some((100, 200)),
        };
        assert_eq!(view_from_json(&view_json(&v)).unwrap(), v);
        assert_eq!(view_from_json(&json!({})).unwrap(), ViewSpec::IDENTITY);
        for bad in [
            json!(5),
            json!({"crop": 5}),
            json!({"crop": {"x": 0, "y": 0, "w": 5}}),
            json!({"crop": {"x": 0, "y": 0, "w": 0, "h": 5}}),
            json!({"scale_percent": 5}),
            json!({"scale_percent": "50"}),
            json!({"scale_percent": 50.5}),
            json!({"rotation": 91}),
            json!({"fit": {"w": 5, "h": 5}}),
            json!({"nonsense": 1}),
        ] {
            assert!(view_from_json(&bad).is_err(), "{bad}");
        }
    }
}
