//! The settings of a Computer: what it looks like, how it is streamed, what input it takes, its
//! limits. One typed model, one validation, one place that says who may change what.
//!
//! * [`ComputerSettings`] is the state. [`SettingsPatch`] is a partial update (a list of
//!   [`Field`]/[`Val`] pairs). Both have a strict JSON form: unknown names, wrong types, floats where
//!   an integer is meant, negative numbers and out-of-range values are all refused, naming the
//!   field.
//! * [`plan`] decides, without touching anything, what a patch would do: the new settings and a
//!   [`Change`] per field with its old and new value and how soon it takes effect ([`Effect`]). It
//!   refuses with a typed [`SettingsError`] that names the field and says why.
//! * The rules, in the order they are applied to each field: the value must be of the right type and
//!   in range; the field must be changeable after the Computer exists; the caller's scope must
//!   be enough; the size must not be locked; and a **hardening** field may only move toward
//!   tighter unless the Computer was created with that field marked `adjustable`. Relations
//!   between fields (a screen inside its allocation, takeover idle shorter than the takeover) are
//!   checked on the result.
//!
//! Applying a plan to the world (the display, the cgroup, the arbiter, the audit) is
//! `Computer::apply_settings`; this module does no I/O.

use crate::capability::Scope;
use serde_json::{json, Map, Value};
use std::collections::BTreeSet;
use std::fmt;

/// Smallest screen side that can be set.
pub const MIN_SIDE: u16 = 160;
/// Largest screen side that can be set (RandR and Xvfb stop at 4096 in this configuration).
pub const MAX_SIDE: u16 = 4096;

/// Who may resize the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ResizePolicy {
    /// Nobody changes the size or rotation of the screen, the operator included, until the
    /// operator lifts the lock (which needs the Computer to have been created with
    /// `resize_policy` adjustable).
    Locked,
    /// Only a token with the `operator` scope (through the API); a viewer's RFB resize request is
    /// refused.
    Operator,
    /// A `control` token (a viewer's RFB request, or the API) or an operator.
    Control,
}

impl ResizePolicy {
    /// Stable name.
    pub fn as_str(self) -> &'static str {
        match self {
            ResizePolicy::Locked => "locked",
            ResizePolicy::Operator => "operator",
            ResizePolicy::Control => "control",
        }
    }

    /// From a name.
    pub fn parse(s: &str) -> Option<ResizePolicy> {
        match s {
            "locked" => Some(ResizePolicy::Locked),
            "operator" => Some(ResizePolicy::Operator),
            "control" => Some(ResizePolicy::Control),
            _ => None,
        }
    }
}

/// A named screen shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Preset {
    /// Its name in the API.
    pub name: &'static str,
    /// Width in pixels.
    pub width: u16,
    /// Height in pixels.
    pub height: u16,
}

/// The presets. `custom` is not in the list: it means "the width and height given".
pub const PRESETS: &[Preset] = &[
    Preset {
        name: "desktop-1080p",
        width: 1920,
        height: 1080,
    },
    Preset {
        name: "desktop-1440p",
        width: 2560,
        height: 1440,
    },
    Preset {
        name: "tablet",
        width: 1180,
        height: 820,
    },
    Preset {
        name: "phone-portrait",
        width: 390,
        height: 844,
    },
    Preset {
        name: "phone-landscape",
        width: 844,
        height: 390,
    },
];

/// The view a new viewer starts with when it does not ask for one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DefaultView {
    /// `[x, y, w, h]` of the screen to show; `None`: all of it.
    pub crop: Option<[u16; 4]>,
    /// Shrink to this many percent (10..=100).
    pub scale_percent: u16,
    /// Clockwise rotation in degrees (0, 90, 180, 270).
    pub rotation: u16,
    /// Fit the result inside this box (never enlarges).
    pub fit: Option<(u16, u16)>,
}

impl Default for DefaultView {
    fn default() -> Self {
        Self {
            crop: None,
            scale_percent: 100,
            rotation: 0,
            fit: None,
        }
    }
}

/// Display settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DisplaySettings {
    /// Screen width now.
    pub width: u16,
    /// Screen height now.
    pub height: u16,
    /// Widest screen the display can ever be (create time: the framebuffer is allocated for it).
    pub max_width: u16,
    /// Tallest screen the display can ever be (create time).
    pub max_height: u16,
    /// Most pixels the screen may have.
    pub max_pixels: u32,
    /// Refresh rate of the screen's mode.
    pub refresh_hz: u16,
    /// Resolution: sets the physical size RandR reports, `Xft.dpi`, and the scale environment of
    /// workloads started afterwards.
    pub dpi: u16,
    /// Rotation of the screen in degrees (0, 90, 180, 270): a quarter turn swaps width and height.
    pub rotation: u16,
}

/// Viewport policy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewportSettings {
    /// Who may resize.
    pub resize_policy: ResizePolicy,
    /// Sustained resizes per minute, all viewers together.
    pub resize_per_min: u16,
    /// Resizes that may happen back to back after a quiet moment.
    pub resize_burst: u16,
    /// A viewer may set its own view (query string, in-band message).
    pub allow_view_requests: bool,
    /// What a viewer sees when it does not ask for something else.
    pub default_view: DefaultView,
}

/// Streaming settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StreamSettings {
    /// Sustained updates per second, per viewer.
    pub max_fps: u16,
    /// Updates that may go out back to back after a quiet moment.
    pub burst: u16,
    /// ZRLE may be used when a viewer offers it.
    pub allow_zrle: bool,
    /// Large incompressible rectangles may go Raw on a fast link.
    pub adaptive_raw: bool,
    /// WebSocket ping interval.
    pub ping_interval_ms: u32,
    /// A stream with no traffic from the viewer for this long is closed.
    pub idle_timeout_ms: u32,
}

/// Input settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InputSettings {
    /// Input events per second a stream may inject, sustained.
    pub rate_per_second: u32,
    /// Input events a stream may send back to back.
    pub rate_burst: u32,
    /// Touch and pen messages are accepted (otherwise refused and counted).
    pub touch: bool,
}

/// Limits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LimitSettings {
    /// Viewers at once.
    pub max_streams: u16,
    /// The Computer closes after this long without input or viewer activity.
    pub idle_timeout_secs: u32,
    /// The Computer closes this long after it was created.
    pub max_lifetime_secs: u32,
    /// A human who injects nothing for this long loses control.
    pub takeover_idle_timeout_secs: u32,
    /// A takeover lasts at most this long.
    pub max_takeover_secs: u32,
    /// cgroup `memory.max`; `None`: no limit.
    pub memory_max_bytes: Option<u64>,
    /// cgroup `pids.max`; `None`: no limit.
    pub pids_max: Option<u64>,
    /// cgroup `cpu.max`, percent of one CPU; `None`: no limit.
    pub cpu_percent: Option<u32>,
}

/// A hardening field that may move toward looser only if the Computer was created with it marked
/// adjustable.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum AdjKey {
    /// `display.max_pixels`.
    MaxPixels,
    /// `limits.max_streams`.
    MaxStreams,
    /// The idle, lifetime and takeover timeouts.
    Timeouts,
    /// `input.rate_per_second` and `input.rate_burst`.
    InputRate,
    /// `input.touch`.
    Touch,
    /// `viewport.resize_policy`.
    ResizePolicy,
    /// `limits.memory_max_bytes`.
    Memory,
    /// `limits.pids_max`.
    Pids,
    /// `limits.cpu_percent`.
    Cpu,
}

impl AdjKey {
    /// Every key.
    pub const ALL: [AdjKey; 9] = [
        AdjKey::MaxPixels,
        AdjKey::MaxStreams,
        AdjKey::Timeouts,
        AdjKey::InputRate,
        AdjKey::Touch,
        AdjKey::ResizePolicy,
        AdjKey::Memory,
        AdjKey::Pids,
        AdjKey::Cpu,
    ];

    /// Stable name.
    pub fn as_str(self) -> &'static str {
        match self {
            AdjKey::MaxPixels => "max_pixels",
            AdjKey::MaxStreams => "max_streams",
            AdjKey::Timeouts => "timeouts",
            AdjKey::InputRate => "input_rate",
            AdjKey::Touch => "touch",
            AdjKey::ResizePolicy => "resize_policy",
            AdjKey::Memory => "memory",
            AdjKey::Pids => "pids",
            AdjKey::Cpu => "cpu",
        }
    }

    /// From a name.
    pub fn parse(s: &str) -> Option<AdjKey> {
        AdjKey::ALL.into_iter().find(|k| k.as_str() == s)
    }
}

/// All the settings of one Computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComputerSettings {
    /// Display.
    pub display: DisplaySettings,
    /// Viewport policy.
    pub viewport: ViewportSettings,
    /// Streaming.
    pub stream: StreamSettings,
    /// Input.
    pub input: InputSettings,
    /// Limits.
    pub limits: LimitSettings,
    /// Hardening fields this Computer may loosen at run time (fixed at creation).
    pub adjustable: BTreeSet<AdjKey>,
}

impl Default for ComputerSettings {
    fn default() -> Self {
        Self {
            display: DisplaySettings {
                width: 1280,
                height: 800,
                max_width: 2560,
                max_height: 2560,
                max_pixels: 2560 * 1600,
                refresh_hz: 60,
                dpi: 96,
                rotation: 0,
            },
            viewport: ViewportSettings {
                resize_policy: ResizePolicy::Control,
                resize_per_min: 60,
                resize_burst: 6,
                allow_view_requests: true,
                default_view: DefaultView::default(),
            },
            stream: StreamSettings {
                max_fps: 30,
                burst: 3,
                allow_zrle: true,
                adaptive_raw: true,
                ping_interval_ms: 15_000,
                idle_timeout_ms: 60_000,
            },
            input: InputSettings {
                rate_per_second: 600,
                rate_burst: 300,
                touch: true,
            },
            limits: LimitSettings {
                max_streams: 4,
                idle_timeout_secs: 30 * 60,
                max_lifetime_secs: 4 * 3600,
                takeover_idle_timeout_secs: 5 * 60,
                max_takeover_secs: 30 * 60,
                memory_max_bytes: Some(4 << 30),
                pids_max: Some(2048),
                cpu_percent: None,
            },
            adjustable: BTreeSet::new(),
        }
    }
}

/// How soon a changed field takes effect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    /// On the display or the Computer at once; every viewer is told.
    Immediately,
    /// Open streams pick it up with their next frame, message or tick.
    NextFrame,
    /// Workloads started after the change (processes already running keep what they have).
    NextWorkload,
    /// Streams opened after the change.
    NextStream,
}

impl Effect {
    /// Stable name.
    pub fn as_str(self) -> &'static str {
        match self {
            Effect::Immediately => "immediately",
            Effect::NextFrame => "next_frame",
            Effect::NextWorkload => "next_workload",
            Effect::NextStream => "next_stream",
        }
    }
}

/// Every setting that has a name in the API. A variant is named after its dotted name
/// (`DisplayWidth` is `display.width`); [`Field::name`] and [`Field::parse`] convert.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[allow(missing_docs)]
pub enum Field {
    DisplayWidth,
    DisplayHeight,
    DisplayMaxWidth,
    DisplayMaxHeight,
    DisplayMaxPixels,
    DisplayRefreshHz,
    DisplayDpi,
    DisplayRotation,
    ViewportResizePolicy,
    ViewportResizePerMin,
    ViewportResizeBurst,
    ViewportAllowViewRequests,
    ViewportDefaultCrop,
    ViewportDefaultScale,
    ViewportDefaultRotation,
    ViewportDefaultFit,
    StreamMaxFps,
    StreamBurst,
    StreamAllowZrle,
    StreamAdaptiveRaw,
    StreamPingIntervalMs,
    StreamIdleTimeoutMs,
    InputRatePerSecond,
    InputRateBurst,
    InputTouch,
    LimitsMaxStreams,
    LimitsIdleTimeoutSecs,
    LimitsMaxLifetimeSecs,
    LimitsTakeoverIdleTimeoutSecs,
    LimitsMaxTakeoverSecs,
    LimitsMemoryMaxBytes,
    LimitsPidsMax,
    LimitsCpuPercent,
}

/// The value of a field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Val {
    /// An integer.
    U(u64),
    /// A flag.
    B(bool),
    /// A resize policy.
    Policy(ResizePolicy),
    /// An integer or "none".
    Opt(Option<u64>),
    /// A region `[x, y, w, h]` or "none".
    Rect(Option<[u16; 4]>),
    /// A box `(w, h)` or "none".
    Pair(Option<(u16, u16)>),
}

impl fmt::Display for Val {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Val::U(n) => write!(f, "{n}"),
            Val::B(b) => write!(f, "{b}"),
            Val::Policy(p) => f.write_str(p.as_str()),
            Val::Opt(None) | Val::Rect(None) | Val::Pair(None) => f.write_str("none"),
            Val::Opt(Some(n)) => write!(f, "{n}"),
            Val::Rect(Some([x, y, w, h])) => write!(f, "{x},{y},{w}x{h}"),
            Val::Pair(Some((w, h))) => write!(f, "{w}x{h}"),
        }
    }
}

impl Val {
    /// JSON form.
    pub fn to_json(self) -> Value {
        match self {
            Val::U(n) => json!(n),
            Val::B(b) => json!(b),
            Val::Policy(p) => json!(p.as_str()),
            Val::Opt(o) => json!(o),
            Val::Rect(None) | Val::Pair(None) => Value::Null,
            Val::Rect(Some([x, y, w, h])) => json!({ "x": x, "y": y, "w": w, "h": h }),
            Val::Pair(Some((w, h))) => json!({ "w": w, "h": h }),
        }
    }
}

/// What kind of caller a change is made by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Who {
    /// At creation: every field may be set, nothing is a loosening.
    Create,
    /// A token with this scope.
    Token(Scope),
}

/// Why a settings change was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Code {
    /// The JSON value has the wrong type.
    BadType,
    /// No such setting.
    UnknownField,
    /// Outside the allowed range.
    OutOfRange,
    /// Fine on its own, wrong in combination with another setting.
    Inconsistent,
    /// The caller's scope may not change this field.
    Forbidden,
    /// The field is fixed when the Computer is created.
    Immutable,
    /// A hardening field would move toward looser and was not created adjustable.
    Loosens,
    /// The screen size is locked.
    SizeLocked,
    /// This Computer's backend cannot do it.
    Unsupported,
    /// Too many screen changes too fast.
    RateLimited,
    /// The backend tried and failed; nothing was changed.
    ApplyFailed,
}

impl Code {
    /// Stable code for the API and the audit.
    pub fn as_str(self) -> &'static str {
        match self {
            Code::BadType => "bad_type",
            Code::UnknownField => "unknown_field",
            Code::OutOfRange => "out_of_range",
            Code::Inconsistent => "inconsistent",
            Code::Forbidden => "forbidden_field",
            Code::Immutable => "immutable_field",
            Code::Loosens => "loosens_hardening",
            Code::SizeLocked => "size_locked",
            Code::Unsupported => "unsupported",
            Code::RateLimited => "rate_limited",
            Code::ApplyFailed => "apply_failed",
        }
    }
}

/// A refused settings change, naming the field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingsError {
    /// The dotted name of the field (as in the API), or the path that was not understood.
    pub field: String,
    /// Why.
    pub code: Code,
    /// A short, fixed-vocabulary explanation (never echoes unbounded input).
    pub detail: String,
}

impl SettingsError {
    fn new(field: impl Into<String>, code: Code, detail: impl Into<String>) -> Self {
        Self {
            field: field.into(),
            code,
            detail: detail.into(),
        }
    }
}

impl fmt::Display for SettingsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}: {} ({})",
            self.field,
            self.code.as_str(),
            self.detail
        )
    }
}

impl std::error::Error for SettingsError {}

/// Hardening direction of a field.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Hard {
    /// Not a hardening field: any valid value.
    Free,
    /// A smaller number is tighter.
    Lower(AdjKey),
    /// A flag that is tighter when false.
    FlagOff(AdjKey),
    /// The resize policy: Locked is tightest.
    Policy(AdjKey),
}

/// What a field needs, in one place.
struct Rule {
    name: &'static str,
    /// Fixed at creation.
    create_only: bool,
    effect: Effect,
    hard: Hard,
}

impl Field {
    /// Every field, in the order they are reported.
    pub const ALL: [Field; 33] = [
        Field::DisplayWidth,
        Field::DisplayHeight,
        Field::DisplayMaxWidth,
        Field::DisplayMaxHeight,
        Field::DisplayMaxPixels,
        Field::DisplayRefreshHz,
        Field::DisplayDpi,
        Field::DisplayRotation,
        Field::ViewportResizePolicy,
        Field::ViewportResizePerMin,
        Field::ViewportResizeBurst,
        Field::ViewportAllowViewRequests,
        Field::ViewportDefaultCrop,
        Field::ViewportDefaultScale,
        Field::ViewportDefaultRotation,
        Field::ViewportDefaultFit,
        Field::StreamMaxFps,
        Field::StreamBurst,
        Field::StreamAllowZrle,
        Field::StreamAdaptiveRaw,
        Field::StreamPingIntervalMs,
        Field::StreamIdleTimeoutMs,
        Field::InputRatePerSecond,
        Field::InputRateBurst,
        Field::InputTouch,
        Field::LimitsMaxStreams,
        Field::LimitsIdleTimeoutSecs,
        Field::LimitsMaxLifetimeSecs,
        Field::LimitsTakeoverIdleTimeoutSecs,
        Field::LimitsMaxTakeoverSecs,
        Field::LimitsMemoryMaxBytes,
        Field::LimitsPidsMax,
        Field::LimitsCpuPercent,
    ];

    fn rule(self) -> Rule {
        use Effect::*;
        use Field::*;
        let r = |name, create_only, effect, hard| Rule {
            name,
            create_only,
            effect,
            hard,
        };
        match self {
            DisplayWidth => r("display.width", false, Immediately, Hard::Free),
            DisplayHeight => r("display.height", false, Immediately, Hard::Free),
            DisplayMaxWidth => r("display.max_width", true, Immediately, Hard::Free),
            DisplayMaxHeight => r("display.max_height", true, Immediately, Hard::Free),
            DisplayMaxPixels => r(
                "display.max_pixels",
                false,
                Immediately,
                Hard::Lower(AdjKey::MaxPixels),
            ),
            DisplayRefreshHz => r("display.refresh_hz", false, Immediately, Hard::Free),
            DisplayDpi => r("display.dpi", false, Immediately, Hard::Free),
            DisplayRotation => r("display.rotation", false, Immediately, Hard::Free),
            ViewportResizePolicy => r(
                "viewport.resize_policy",
                false,
                Immediately,
                Hard::Policy(AdjKey::ResizePolicy),
            ),
            ViewportResizePerMin => r("viewport.resize_per_min", false, Immediately, Hard::Free),
            ViewportResizeBurst => r("viewport.resize_burst", false, Immediately, Hard::Free),
            ViewportAllowViewRequests => {
                r("viewport.allow_view_requests", false, NextFrame, Hard::Free)
            }
            ViewportDefaultCrop => r("viewport.default_view.crop", false, NextFrame, Hard::Free),
            ViewportDefaultScale => r(
                "viewport.default_view.scale_percent",
                false,
                NextFrame,
                Hard::Free,
            ),
            ViewportDefaultRotation => r(
                "viewport.default_view.rotation",
                false,
                NextFrame,
                Hard::Free,
            ),
            ViewportDefaultFit => r("viewport.default_view.fit", false, NextFrame, Hard::Free),
            StreamMaxFps => r("stream.max_fps", false, NextFrame, Hard::Free),
            StreamBurst => r("stream.burst", false, NextFrame, Hard::Free),
            StreamAllowZrle => r("stream.allow_zrle", false, NextFrame, Hard::Free),
            StreamAdaptiveRaw => r("stream.adaptive_raw", false, NextFrame, Hard::Free),
            StreamPingIntervalMs => r("stream.ping_interval_ms", false, NextFrame, Hard::Free),
            StreamIdleTimeoutMs => r("stream.idle_timeout_ms", false, NextFrame, Hard::Free),
            InputRatePerSecond => r(
                "input.rate_per_second",
                false,
                NextFrame,
                Hard::Lower(AdjKey::InputRate),
            ),
            InputRateBurst => r(
                "input.rate_burst",
                false,
                NextFrame,
                Hard::Lower(AdjKey::InputRate),
            ),
            InputTouch => r(
                "input.touch",
                false,
                NextFrame,
                Hard::FlagOff(AdjKey::Touch),
            ),
            LimitsMaxStreams => r(
                "limits.max_streams",
                false,
                NextStream,
                Hard::Lower(AdjKey::MaxStreams),
            ),
            LimitsIdleTimeoutSecs => r(
                "limits.idle_timeout_secs",
                false,
                Immediately,
                Hard::Lower(AdjKey::Timeouts),
            ),
            LimitsMaxLifetimeSecs => r(
                "limits.max_lifetime_secs",
                false,
                Immediately,
                Hard::Lower(AdjKey::Timeouts),
            ),
            LimitsTakeoverIdleTimeoutSecs => r(
                "limits.takeover_idle_timeout_secs",
                false,
                Immediately,
                Hard::Lower(AdjKey::Timeouts),
            ),
            LimitsMaxTakeoverSecs => r(
                "limits.max_takeover_secs",
                false,
                Immediately,
                Hard::Lower(AdjKey::Timeouts),
            ),
            LimitsMemoryMaxBytes => r(
                "limits.memory_max_bytes",
                false,
                Immediately,
                Hard::Lower(AdjKey::Memory),
            ),
            LimitsPidsMax => r(
                "limits.pids_max",
                false,
                Immediately,
                Hard::Lower(AdjKey::Pids),
            ),
            LimitsCpuPercent => r(
                "limits.cpu_percent",
                false,
                Immediately,
                Hard::Lower(AdjKey::Cpu),
            ),
        }
    }

    /// The dotted name used in the API and the audit.
    pub fn name(self) -> &'static str {
        self.rule().name
    }

    /// The field with this dotted name.
    pub fn parse(name: &str) -> Option<Field> {
        Field::ALL.into_iter().find(|f| f.name() == name)
    }

    /// True for fields that cannot change after the Computer exists.
    pub fn create_only(self) -> bool {
        self.rule().create_only
    }

    /// How soon a change takes effect. The display fields are `Immediately` on the screen itself;
    /// `NextWorkload` is added by the caller for `display.dpi` (see [`Change::effect`]).
    pub fn effect(self) -> Effect {
        self.rule().effect
    }

    /// True for fields that describe the display and so need the display backend.
    pub fn is_display(self) -> bool {
        matches!(
            self,
            Field::DisplayWidth
                | Field::DisplayHeight
                | Field::DisplayRefreshHz
                | Field::DisplayDpi
                | Field::DisplayRotation
        )
    }

    /// True for fields the size lock freezes.
    fn is_size(self) -> bool {
        matches!(
            self,
            Field::DisplayWidth | Field::DisplayHeight | Field::DisplayRotation
        )
    }

    /// True for the purely view-side fields a `control` token may change.
    fn is_view_side(self) -> bool {
        matches!(
            self,
            Field::ViewportDefaultCrop
                | Field::ViewportDefaultScale
                | Field::ViewportDefaultRotation
                | Field::ViewportDefaultFit
        )
    }

    /// The allowed range of an integer field.
    fn range(self) -> Option<(u64, u64)> {
        let side = (u64::from(MIN_SIDE), u64::from(MAX_SIDE));
        Some(match self {
            Field::DisplayWidth | Field::DisplayHeight => side,
            Field::DisplayMaxWidth | Field::DisplayMaxHeight => side,
            Field::DisplayMaxPixels => (u64::from(MIN_SIDE) * u64::from(MIN_SIDE), 4096 * 4096),
            Field::DisplayRefreshHz => (10, 240),
            Field::DisplayDpi => (48, 480),
            Field::ViewportResizePerMin => (1, 600),
            Field::ViewportResizeBurst => (1, 60),
            Field::ViewportDefaultScale => (10, 100),
            Field::StreamMaxFps => (1, 120),
            Field::StreamBurst => (1, 32),
            Field::StreamPingIntervalMs => (1_000, 300_000),
            Field::StreamIdleTimeoutMs => (5_000, 3_600_000),
            Field::InputRatePerSecond | Field::InputRateBurst => (1, 10_000),
            Field::LimitsMaxStreams => (1, 64),
            Field::LimitsIdleTimeoutSecs => (30, 86_400),
            Field::LimitsMaxLifetimeSecs => (60, 86_400),
            Field::LimitsTakeoverIdleTimeoutSecs => (5, 3_600),
            Field::LimitsMaxTakeoverSecs => (30, 86_400),
            Field::LimitsMemoryMaxBytes => (16 << 20, 1 << 40),
            Field::LimitsPidsMax => (8, 4_194_304),
            Field::LimitsCpuPercent => (1, 6_400),
            _ => return None,
        })
    }
}

/// What a field is, for the schema endpoint and the documentation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FieldInfo {
    /// Dotted name.
    pub name: &'static str,
    /// Fixed when the Computer is created.
    pub create_only: bool,
    /// How soon a change takes effect.
    pub effect: Effect,
    /// The lowest scope that may change it: `"control"` (the display fields only while
    /// `viewport.resize_policy` is `control`) or `"operator"`.
    pub min_scope: &'static str,
    /// `"none"`, `"lower_is_tighter"`, `"off_is_tighter"` or `"locked_is_tighter"`.
    pub hardening: &'static str,
    /// The `adjustable` name that allows loosening it.
    pub adjustable_key: Option<AdjKey>,
    /// Allowed range of an integer field (inclusive).
    pub range: Option<(u64, u64)>,
}

impl Field {
    /// Describes this field.
    pub fn info(self) -> FieldInfo {
        let r = self.rule();
        FieldInfo {
            name: r.name,
            create_only: r.create_only,
            effect: r.effect,
            min_scope: if r.create_only {
                "operator (creation only)"
            } else if self.is_view_side() || self.is_display() {
                "control"
            } else {
                "operator"
            },
            hardening: match r.hard {
                Hard::Free => "none",
                Hard::Lower(_) => "lower_is_tighter",
                Hard::FlagOff(_) => "off_is_tighter",
                Hard::Policy(_) => "locked_is_tighter",
            },
            adjustable_key: self.hard_key(),
            range: self.range(),
        }
    }
}

impl ComputerSettings {
    /// The current value of a field.
    pub fn get(&self, f: Field) -> Val {
        use Field::*;
        match f {
            DisplayWidth => Val::U(u64::from(self.display.width)),
            DisplayHeight => Val::U(u64::from(self.display.height)),
            DisplayMaxWidth => Val::U(u64::from(self.display.max_width)),
            DisplayMaxHeight => Val::U(u64::from(self.display.max_height)),
            DisplayMaxPixels => Val::U(u64::from(self.display.max_pixels)),
            DisplayRefreshHz => Val::U(u64::from(self.display.refresh_hz)),
            DisplayDpi => Val::U(u64::from(self.display.dpi)),
            DisplayRotation => Val::U(u64::from(self.display.rotation)),
            ViewportResizePolicy => Val::Policy(self.viewport.resize_policy),
            ViewportResizePerMin => Val::U(u64::from(self.viewport.resize_per_min)),
            ViewportResizeBurst => Val::U(u64::from(self.viewport.resize_burst)),
            ViewportAllowViewRequests => Val::B(self.viewport.allow_view_requests),
            ViewportDefaultCrop => Val::Rect(self.viewport.default_view.crop),
            ViewportDefaultScale => Val::U(u64::from(self.viewport.default_view.scale_percent)),
            ViewportDefaultRotation => Val::U(u64::from(self.viewport.default_view.rotation)),
            ViewportDefaultFit => Val::Pair(self.viewport.default_view.fit),
            StreamMaxFps => Val::U(u64::from(self.stream.max_fps)),
            StreamBurst => Val::U(u64::from(self.stream.burst)),
            StreamAllowZrle => Val::B(self.stream.allow_zrle),
            StreamAdaptiveRaw => Val::B(self.stream.adaptive_raw),
            StreamPingIntervalMs => Val::U(u64::from(self.stream.ping_interval_ms)),
            StreamIdleTimeoutMs => Val::U(u64::from(self.stream.idle_timeout_ms)),
            InputRatePerSecond => Val::U(u64::from(self.input.rate_per_second)),
            InputRateBurst => Val::U(u64::from(self.input.rate_burst)),
            InputTouch => Val::B(self.input.touch),
            LimitsMaxStreams => Val::U(u64::from(self.limits.max_streams)),
            LimitsIdleTimeoutSecs => Val::U(u64::from(self.limits.idle_timeout_secs)),
            LimitsMaxLifetimeSecs => Val::U(u64::from(self.limits.max_lifetime_secs)),
            LimitsTakeoverIdleTimeoutSecs => {
                Val::U(u64::from(self.limits.takeover_idle_timeout_secs))
            }
            LimitsMaxTakeoverSecs => Val::U(u64::from(self.limits.max_takeover_secs)),
            LimitsMemoryMaxBytes => Val::Opt(self.limits.memory_max_bytes),
            LimitsPidsMax => Val::Opt(self.limits.pids_max),
            LimitsCpuPercent => Val::Opt(self.limits.cpu_percent.map(u64::from)),
        }
    }

    /// Stores a value that has already been validated (the types and ranges are checked by
    /// [`plan`], not here; an impossible narrowing is clamped).
    fn put(&mut self, f: Field, v: Val) {
        use Field::*;
        fn n16(v: Val) -> u16 {
            match v {
                Val::U(n) => u16::try_from(n).unwrap_or(u16::MAX),
                _ => 0,
            }
        }
        fn n32(v: Val) -> u32 {
            match v {
                Val::U(n) => u32::try_from(n).unwrap_or(u32::MAX),
                _ => 0,
            }
        }
        fn flag(v: Val) -> bool {
            matches!(v, Val::B(true))
        }
        match f {
            DisplayWidth => self.display.width = n16(v),
            DisplayHeight => self.display.height = n16(v),
            DisplayMaxWidth => self.display.max_width = n16(v),
            DisplayMaxHeight => self.display.max_height = n16(v),
            DisplayMaxPixels => self.display.max_pixels = n32(v),
            DisplayRefreshHz => self.display.refresh_hz = n16(v),
            DisplayDpi => self.display.dpi = n16(v),
            DisplayRotation => self.display.rotation = n16(v),
            ViewportResizePolicy => {
                if let Val::Policy(p) = v {
                    self.viewport.resize_policy = p;
                }
            }
            ViewportResizePerMin => self.viewport.resize_per_min = n16(v),
            ViewportResizeBurst => self.viewport.resize_burst = n16(v),
            ViewportAllowViewRequests => self.viewport.allow_view_requests = flag(v),
            ViewportDefaultCrop => {
                if let Val::Rect(r) = v {
                    self.viewport.default_view.crop = r;
                }
            }
            ViewportDefaultScale => self.viewport.default_view.scale_percent = n16(v),
            ViewportDefaultRotation => self.viewport.default_view.rotation = n16(v),
            ViewportDefaultFit => {
                if let Val::Pair(p) = v {
                    self.viewport.default_view.fit = p;
                }
            }
            StreamMaxFps => self.stream.max_fps = n16(v),
            StreamBurst => self.stream.burst = n16(v),
            StreamAllowZrle => self.stream.allow_zrle = flag(v),
            StreamAdaptiveRaw => self.stream.adaptive_raw = flag(v),
            StreamPingIntervalMs => self.stream.ping_interval_ms = n32(v),
            StreamIdleTimeoutMs => self.stream.idle_timeout_ms = n32(v),
            InputRatePerSecond => self.input.rate_per_second = n32(v),
            InputRateBurst => self.input.rate_burst = n32(v),
            InputTouch => self.input.touch = flag(v),
            LimitsMaxStreams => self.limits.max_streams = n16(v),
            LimitsIdleTimeoutSecs => self.limits.idle_timeout_secs = n32(v),
            LimitsMaxLifetimeSecs => self.limits.max_lifetime_secs = n32(v),
            LimitsTakeoverIdleTimeoutSecs => self.limits.takeover_idle_timeout_secs = n32(v),
            LimitsMaxTakeoverSecs => self.limits.max_takeover_secs = n32(v),
            LimitsMemoryMaxBytes => {
                if let Val::Opt(o) = v {
                    self.limits.memory_max_bytes = o;
                }
            }
            LimitsPidsMax => {
                if let Val::Opt(o) = v {
                    self.limits.pids_max = o;
                }
            }
            LimitsCpuPercent => {
                if let Val::Opt(o) = v {
                    self.limits.cpu_percent = o.map(|n| u32::try_from(n).unwrap_or(u32::MAX));
                }
            }
        }
    }

    /// The scale factor of the display, in percent of 96 dpi.
    pub fn scale_percent(&self) -> u32 {
        (u32::from(self.display.dpi) * 100 + 48) / 96
    }

    /// The viewport as the RFB layer wants it: the view a viewer starts with.
    pub fn default_view(&self) -> computer_display::ViewSpec {
        let d = &self.viewport.default_view;
        computer_display::ViewSpec {
            crop: d
                .crop
                .map(|[x, y, w, h]| computer_display::Rect { x, y, w, h }),
            scale_percent: d.scale_percent,
            rotation: computer_display::Rotation::from_degrees(u32::from(d.rotation))
                .unwrap_or_default(),
            fit: d.fit,
        }
    }

    /// The streaming settings as the RFB layer wants them.
    pub fn tuning(&self) -> computer_display::StreamTuning {
        computer_display::StreamTuning {
            max_fps: u32::from(self.stream.max_fps),
            burst: u32::from(self.stream.burst),
            allow_zrle: self.stream.allow_zrle,
            adaptive_raw: self.stream.adaptive_raw,
            allow_view_requests: self.viewport.allow_view_requests,
        }
    }

    /// The JSON form returned by the API.
    pub fn to_json(&self) -> Value {
        let d = &self.display;
        let v = &self.viewport;
        let s = &self.stream;
        let i = &self.input;
        let l = &self.limits;
        json!({
            "display": {
                "width": d.width, "height": d.height,
                "max_width": d.max_width, "max_height": d.max_height, "max_pixels": d.max_pixels,
                "refresh_hz": d.refresh_hz, "dpi": d.dpi, "scale_percent": self.scale_percent(),
                "rotation": d.rotation,
                "orientation": if d.height >= d.width { "portrait" } else { "landscape" },
                "preset": PRESETS.iter().find(|p| (p.width, p.height) == (d.width, d.height)).map_or("custom", |p| p.name),
            },
            "viewport": {
                "resize_policy": v.resize_policy.as_str(),
                "resize_per_min": v.resize_per_min,
                "resize_burst": v.resize_burst,
                "allow_view_requests": v.allow_view_requests,
                "default_view": {
                    "crop": Val::Rect(v.default_view.crop).to_json(),
                    "scale_percent": v.default_view.scale_percent,
                    "rotation": v.default_view.rotation,
                    "fit": Val::Pair(v.default_view.fit).to_json(),
                },
            },
            "stream": {
                "max_fps": s.max_fps, "burst": s.burst,
                "allow_zrle": s.allow_zrle, "adaptive_raw": s.adaptive_raw,
                "ping_interval_ms": s.ping_interval_ms, "idle_timeout_ms": s.idle_timeout_ms,
            },
            "input": {
                "rate_per_second": i.rate_per_second, "rate_burst": i.rate_burst, "touch": i.touch,
            },
            "limits": {
                "max_streams": l.max_streams,
                "idle_timeout_secs": l.idle_timeout_secs,
                "max_lifetime_secs": l.max_lifetime_secs,
                "takeover_idle_timeout_secs": l.takeover_idle_timeout_secs,
                "max_takeover_secs": l.max_takeover_secs,
                "memory_max_bytes": l.memory_max_bytes,
                "pids_max": l.pids_max,
                "cpu_percent": l.cpu_percent,
            },
            "adjustable": self.adjustable.iter().map(|k| k.as_str()).collect::<Vec<_>>(),
        })
    }

    /// The settings a Computer of this spec starts with: the defaults, the spec's own size,
    /// timeouts and cgroup limits, then the spec's settings patch.
    pub fn for_spec(
        spec: &crate::backend::ComputerSpec,
    ) -> Result<ComputerSettings, SettingsError> {
        let mut s = ComputerSettings::default();
        let secs = |d: std::time::Duration| u32::try_from(d.as_secs().max(1)).unwrap_or(u32::MAX);
        s.display.width = spec.width;
        s.display.height = spec.height;
        s.limits.max_lifetime_secs = secs(spec.max_lifetime);
        s.limits.idle_timeout_secs = secs(spec.idle_timeout);
        s.limits.takeover_idle_timeout_secs = secs(spec.takeover_idle_timeout);
        s.limits.max_takeover_secs = secs(spec.max_takeover);
        let c = spec.hardening.cgroup.limits;
        s.limits.memory_max_bytes = c.memory_max_bytes;
        s.limits.pids_max = c.pids_max;
        s.limits.cpu_percent = c.cpu_percent;
        // The allocation box follows the size asked for when the defaults would be too small.
        s.display.max_width = s.display.max_width.max(s.display.width);
        s.display.max_height = s.display.max_height.max(s.display.height);
        s.display.max_pixels = s
            .display
            .max_pixels
            .max(u32::from(s.display.width) * u32::from(s.display.height));
        Ok(plan_inner(&s, &spec.settings, Who::Create)?.next)
    }
}

/// A partial update: the fields to set, in the order given (a later entry for the same field
/// wins).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SettingsPatch {
    /// The fields to set.
    pub set: Vec<(Field, Val)>,
    /// Hardening fields this Computer may loosen later (creation only).
    pub adjustable: Option<BTreeSet<AdjKey>>,
}

impl SettingsPatch {
    /// A patch that sets nothing.
    pub fn is_empty(&self) -> bool {
        self.set.is_empty() && self.adjustable.is_none()
    }

    /// Adds `f = v`.
    pub fn with(mut self, f: Field, v: Val) -> Self {
        self.set.push((f, v));
        self
    }

    /// Parses the JSON form: `{"display": {"dpi": 144}, "stream": {"max_fps": 15}}`. See the module
    /// documentation for how strict it is. `display.preset` and `display.scale_percent` are
    /// accepted here and turned into the fields they stand for (explicit `width`, `height` and
    /// `dpi` in the same patch win).
    pub fn from_json(v: &Value) -> Result<SettingsPatch, SettingsError> {
        let Value::Object(top) = v else {
            return Err(SettingsError::new(
                "",
                Code::BadType,
                "settings must be an object",
            ));
        };
        let mut patch = SettingsPatch::default();
        let mut explicit: Vec<(Field, Val)> = Vec::new();
        for (group, body) in top {
            if group == "adjustable" {
                let Value::Array(items) = body else {
                    return Err(SettingsError::new(
                        "adjustable",
                        Code::BadType,
                        "an array of names",
                    ));
                };
                let mut set = BTreeSet::new();
                for item in items {
                    let key = item.as_str().and_then(AdjKey::parse).ok_or_else(|| {
                        SettingsError::new(
                            "adjustable",
                            Code::UnknownField,
                            "not an adjustable name",
                        )
                    })?;
                    set.insert(key);
                }
                patch.adjustable = Some(set);
                continue;
            }
            if !matches!(
                group.as_str(),
                "display" | "viewport" | "stream" | "input" | "limits"
            ) {
                return Err(SettingsError::new(
                    group.as_str(),
                    Code::UnknownField,
                    "no such group",
                ));
            }
            let Value::Object(members) = body else {
                return Err(SettingsError::new(
                    group.as_str(),
                    Code::BadType,
                    "a group is an object",
                ));
            };
            for (key, val) in members {
                let path = format!("{group}.{key}");
                if path == "viewport.default_view" {
                    let Value::Object(dv) = val else {
                        return Err(SettingsError::new(path, Code::BadType, "an object"));
                    };
                    for (k2, v2) in dv {
                        let p2 = format!("viewport.default_view.{k2}");
                        let f = Field::parse(&p2).ok_or_else(|| {
                            SettingsError::new(p2.clone(), Code::UnknownField, "no such setting")
                        })?;
                        explicit.push((f, parse_val(f, &p2, v2)?));
                    }
                    continue;
                }
                match path.as_str() {
                    "display.preset" => {
                        let name = val.as_str().ok_or_else(|| {
                            SettingsError::new(path.clone(), Code::BadType, "a preset name")
                        })?;
                        if name == "custom" {
                            continue;
                        }
                        let p = PRESETS.iter().find(|p| p.name == name).ok_or_else(|| {
                            SettingsError::new(path.clone(), Code::OutOfRange, "not a preset name")
                        })?;
                        patch
                            .set
                            .push((Field::DisplayWidth, Val::U(u64::from(p.width))));
                        patch
                            .set
                            .push((Field::DisplayHeight, Val::U(u64::from(p.height))));
                    }
                    "display.scale_percent" => {
                        let n = val.as_u64().ok_or_else(|| {
                            SettingsError::new(path.clone(), Code::BadType, "a whole number")
                        })?;
                        if !(50..=500).contains(&n) {
                            return Err(SettingsError::new(path, Code::OutOfRange, "50..=500"));
                        }
                        patch
                            .set
                            .push((Field::DisplayDpi, Val::U((n * 96 + 50) / 100)));
                    }
                    _ => {
                        let f = Field::parse(&path).ok_or_else(|| {
                            SettingsError::new(path.clone(), Code::UnknownField, "no such setting")
                        })?;
                        explicit.push((f, parse_val(f, &path, val)?));
                    }
                }
            }
        }
        patch.set.extend(explicit);
        Ok(patch)
    }
}

/// One JSON value as the value of `f`.
fn parse_val(f: Field, path: &str, v: &Value) -> Result<Val, SettingsError> {
    let bad = |detail: &str| SettingsError::new(path, Code::BadType, detail);
    let int = |v: &Value| {
        v.as_u64()
            .ok_or_else(|| bad("a whole number, not negative"))
    };
    let in_range = |n: u64| -> Result<u64, SettingsError> {
        match f.range() {
            Some((lo, hi)) if n < lo || n > hi => Err(SettingsError::new(
                path,
                Code::OutOfRange,
                format!("{lo}..={hi}"),
            )),
            _ => Ok(n),
        }
    };
    use Field::*;
    Ok(match f {
        ViewportAllowViewRequests | StreamAllowZrle | StreamAdaptiveRaw | InputTouch => {
            Val::B(v.as_bool().ok_or_else(|| bad("true or false"))?)
        }
        ViewportResizePolicy => {
            let s = v.as_str().ok_or_else(|| bad("a policy name"))?;
            Val::Policy(ResizePolicy::parse(s).ok_or_else(|| {
                SettingsError::new(path, Code::OutOfRange, "locked, operator or control")
            })?)
        }
        DisplayRotation | ViewportDefaultRotation => {
            let n = int(v)?;
            if !matches!(n, 0 | 90 | 180 | 270) {
                return Err(SettingsError::new(
                    path,
                    Code::OutOfRange,
                    "0, 90, 180 or 270",
                ));
            }
            Val::U(n)
        }
        LimitsMemoryMaxBytes | LimitsPidsMax | LimitsCpuPercent => {
            if v.is_null() {
                Val::Opt(None)
            } else {
                Val::Opt(Some(in_range(int(v)?)?))
            }
        }
        ViewportDefaultCrop => {
            if v.is_null() {
                Val::Rect(None)
            } else {
                let o = exact_object(v, path, &["x", "y", "w", "h"])?;
                let g = |k: &str| -> Result<u16, SettingsError> {
                    let n = int(&o[k])?;
                    u16::try_from(n)
                        .map_err(|_| SettingsError::new(path, Code::OutOfRange, "0..=65535"))
                };
                let r = [g("x")?, g("y")?, g("w")?, g("h")?];
                if r[2] == 0 || r[3] == 0 {
                    return Err(SettingsError::new(
                        path,
                        Code::OutOfRange,
                        "a crop has an area",
                    ));
                }
                if u32::from(r[0]) + u32::from(r[2]) > u32::from(u16::MAX)
                    || u32::from(r[1]) + u32::from(r[3]) > u32::from(u16::MAX)
                {
                    return Err(SettingsError::new(
                        path,
                        Code::OutOfRange,
                        "outside 16 bits",
                    ));
                }
                Val::Rect(Some(r))
            }
        }
        ViewportDefaultFit => {
            if v.is_null() {
                Val::Pair(None)
            } else {
                let o = exact_object(v, path, &["w", "h"])?;
                let g = |k: &str| -> Result<u16, SettingsError> {
                    let n = int(&o[k])?;
                    if !(16..=u64::from(MAX_SIDE)).contains(&n) {
                        return Err(SettingsError::new(path, Code::OutOfRange, "16..=4096"));
                    }
                    u16::try_from(n)
                        .map_err(|_| SettingsError::new(path, Code::OutOfRange, "16..=4096"))
                };
                Val::Pair(Some((g("w")?, g("h")?)))
            }
        }
        _ => Val::U(in_range(int(v)?)?),
    })
}

/// An object with exactly these keys.
fn exact_object<'a>(
    v: &'a Value,
    path: &str,
    keys: &[&str],
) -> Result<&'a Map<String, Value>, SettingsError> {
    let o = v
        .as_object()
        .ok_or_else(|| SettingsError::new(path, Code::BadType, "an object or null"))?;
    if o.len() != keys.len() || !keys.iter().all(|k| o.contains_key(*k)) {
        return Err(SettingsError::new(
            path,
            Code::BadType,
            format!("exactly the keys {}", keys.join(", ")),
        ));
    }
    Ok(o)
}

/// One field that a plan changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    /// Which.
    pub field: Field,
    /// Before.
    pub old: Val,
    /// After.
    pub new: Val,
    /// How soon it takes effect.
    pub effect: Effect,
}

/// What a patch would do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    /// The settings after the patch.
    pub next: ComputerSettings,
    /// The fields that differ, in the order they were applied.
    pub changes: Vec<Change>,
}

impl Plan {
    /// True when the patch changes nothing.
    pub fn is_noop(&self) -> bool {
        self.changes.is_empty()
    }

    /// True when the display must be told (size, refresh or resolution).
    pub fn touches_display(&self) -> bool {
        self.changes.iter().any(|c| {
            matches!(
                c.field,
                Field::DisplayWidth
                    | Field::DisplayHeight
                    | Field::DisplayRefreshHz
                    | Field::DisplayDpi
            )
        })
    }

    /// True when the screen geometry (not only its resolution) changes.
    pub fn changes_geometry(&self) -> bool {
        self.changes
            .iter()
            .any(|c| matches!(c.field, Field::DisplayWidth | Field::DisplayHeight))
    }

    /// True when a cgroup limit changes.
    pub fn touches_cgroup(&self) -> bool {
        self.changes.iter().any(|c| {
            matches!(
                c.field,
                Field::LimitsMemoryMaxBytes | Field::LimitsPidsMax | Field::LimitsCpuPercent
            )
        })
    }

    /// True when a takeover timeout changes.
    pub fn touches_takeover_timeouts(&self) -> bool {
        self.changes.iter().any(|c| {
            matches!(
                c.field,
                Field::LimitsTakeoverIdleTimeoutSecs | Field::LimitsMaxTakeoverSecs
            )
        })
    }

    /// `old -> new` for each change, for the audit: field names and values only, bounded.
    pub fn audit_detail(&self) -> String {
        let mut out = String::new();
        let total = self.changes.len();
        for (i, c) in self.changes.iter().enumerate() {
            let piece = format!("{} {}->{}", c.field.name(), c.old, c.new);
            let sep = if out.is_empty() { "" } else { "; " };
            let rest = total - i - 1;
            // Leave room for a "+N more" tail.
            if out.len() + sep.len() + piece.len() + if rest > 0 { 12 } else { 0 } > 240 {
                out.push_str(&format!("{sep}+{} more", total - i));
                break;
            }
            out.push_str(sep);
            out.push_str(&piece);
        }
        out
    }

    /// The changes as JSON for the API.
    pub fn changes_json(&self) -> Value {
        Value::Array(
            self.changes
                .iter()
                .map(|c| {
                    let effect = if c.field == Field::DisplayDpi {
                        // The display takes the new resolution at once; workloads that are already
                        // running keep the scale they were started with.
                        "immediately (running workloads keep theirs; new workloads get it)"
                    } else {
                        c.effect.as_str()
                    };
                    json!({
                        "field": c.field.name(),
                        "old": c.old.to_json(),
                        "new": c.new.to_json(),
                        "effect": effect,
                    })
                })
                .collect(),
        )
    }
}

/// Decides what `patch` would do to `current` when made by `who`. Touches nothing.
pub fn plan(
    current: &ComputerSettings,
    patch: &SettingsPatch,
    who: Who,
) -> Result<Plan, SettingsError> {
    if matches!(who, Who::Token(_)) && patch.adjustable.is_some() {
        return Err(SettingsError::new(
            "adjustable",
            Code::Immutable,
            "fixed when the Computer is created",
        ));
    }
    plan_inner(current, patch, who)
}

fn plan_inner(
    current: &ComputerSettings,
    patch: &SettingsPatch,
    who: Who,
) -> Result<Plan, SettingsError> {
    let mut next = current.clone();
    if let (Who::Create, Some(a)) = (who, &patch.adjustable) {
        next.adjustable = a.clone();
    }
    // The last entry for a field wins.
    let mut entries: Vec<(Field, Val)> = Vec::new();
    for (f, v) in &patch.set {
        entries.retain(|(g, _)| g != f);
        entries.push((*f, *v));
    }
    let named = |f: Field| entries.iter().any(|(g, _)| *g == f);
    let (sets_w, sets_h) = (named(Field::DisplayWidth), named(Field::DisplayHeight));
    let mut changes = Vec::new();
    for (f, v) in &entries {
        let f = *f;
        let name = f.name();
        let old = next.get(f);
        // 1. type and range (already enforced when parsed; a hand-built patch is checked too).
        check_val(f, v)?;
        if let Who::Token(scope) = who {
            // 2. fixed at creation
            if f.create_only() {
                return Err(SettingsError::new(
                    name,
                    Code::Immutable,
                    "fixed when the Computer is created",
                ));
            }
            // 3. the caller's scope
            if *v != old && !scope_may_change(scope, f, next.viewport.resize_policy) {
                return Err(SettingsError::new(
                    name,
                    Code::Forbidden,
                    match scope {
                        Scope::Control => "needs the operator scope",
                        _ => "needs a control or operator scope",
                    },
                ));
            }
            // 4. the lock
            if *v != old && f.is_size() && next.viewport.resize_policy == ResizePolicy::Locked {
                return Err(SettingsError::new(
                    name,
                    Code::SizeLocked,
                    "the screen size is locked",
                ));
            }
            // 5. hardening only gets tighter, unless created adjustable
            if *v != old && loosens(f, old, *v) {
                if let Some(key) = f.hard_key() {
                    if !next.adjustable.contains(&key) {
                        return Err(SettingsError::new(
                            name,
                            Code::Loosens,
                            "would loosen a hardening setting that was not created adjustable",
                        ));
                    }
                }
            }
        }
        if *v != old {
            next.put(f, *v);
            changes.push(Change {
                field: f,
                old,
                new: *v,
                effect: f.effect(),
            });
        }
    }
    // A quarter turn swaps width and height unless the patch gave a size.
    let (old_rot, new_rot) = (current.display.rotation, next.display.rotation);
    if old_rot != new_rot && ((old_rot + 360 - new_rot) % 180 != 0) && !sets_w && !sets_h {
        if let Who::Token(Scope::Control | Scope::Operator) = who {
            if next.viewport.resize_policy == ResizePolicy::Locked {
                return Err(SettingsError::new(
                    "display.rotation",
                    Code::SizeLocked,
                    "the screen size is locked",
                ));
            }
        }
        let (w, h) = (next.display.width, next.display.height);
        next.display.width = h;
        next.display.height = w;
        for (f, o, n) in [(Field::DisplayWidth, w, h), (Field::DisplayHeight, h, w)] {
            if o != n {
                changes.push(Change {
                    field: f,
                    old: Val::U(u64::from(o)),
                    new: Val::U(u64::from(n)),
                    effect: Effect::Immediately,
                });
            }
        }
    }
    if who == Who::Create {
        // The allocation follows a size the patch set, unless the patch also fixed the allocation.
        let d = &mut next.display;
        if !named(Field::DisplayMaxWidth) {
            d.max_width = d.max_width.max(d.width);
        }
        if !named(Field::DisplayMaxHeight) {
            d.max_height = d.max_height.max(d.height);
        }
        if !named(Field::DisplayMaxPixels) {
            d.max_pixels = d.max_pixels.max(u32::from(d.width) * u32::from(d.height));
        }
    }
    // Several entries may have touched the same field: report each field once, first old, last new.
    let mut merged: Vec<Change> = Vec::new();
    for c in changes {
        if let Some(m) = merged.iter_mut().find(|m| m.field == c.field) {
            m.new = c.new;
        } else {
            merged.push(c);
        }
    }
    merged.retain(|c| c.old != c.new);
    check_relations(&next)?;
    Ok(Plan {
        next,
        changes: merged,
    })
}

/// Whether a token of `scope` may change `f` when the resize policy is `policy`.
fn scope_may_change(scope: Scope, f: Field, policy: ResizePolicy) -> bool {
    match scope {
        Scope::Operator => true,
        Scope::Control => f.is_view_side() || (f.is_display() && policy == ResizePolicy::Control),
        _ => false,
    }
}

impl Field {
    fn hard_key(self) -> Option<AdjKey> {
        match self.rule().hard {
            Hard::Free => None,
            Hard::Lower(k) | Hard::FlagOff(k) | Hard::Policy(k) => Some(k),
        }
    }
}

/// Whether moving `f` from `old` to `new` makes a hardening setting looser.
fn loosens(f: Field, old: Val, new: Val) -> bool {
    match (f.rule().hard, old, new) {
        (Hard::Free, _, _) => false,
        (Hard::Lower(_), Val::U(o), Val::U(n)) => n > o,
        // No limit is the loosest of all.
        (Hard::Lower(_), Val::Opt(o), Val::Opt(n)) => match (o, n) {
            (None, _) => false,
            (Some(_), None) => true,
            (Some(o), Some(n)) => n > o,
        },
        (Hard::FlagOff(_), Val::B(o), Val::B(n)) => n && !o,
        (Hard::Policy(_), Val::Policy(o), Val::Policy(n)) => n > o,
        // A value of an unexpected shape is never allowed to count as tightening.
        _ => true,
    }
}

/// The type and range of a value of `f`.
fn check_val(f: Field, v: &Val) -> Result<(), SettingsError> {
    let name = f.name();
    let bad = |c: Code, d: &str| Err(SettingsError::new(name, c, d));
    use Field::*;
    match (f, v) {
        (
            ViewportAllowViewRequests | StreamAllowZrle | StreamAdaptiveRaw | InputTouch,
            Val::B(_),
        ) => Ok(()),
        (ViewportResizePolicy, Val::Policy(_)) => Ok(()),
        (DisplayRotation | ViewportDefaultRotation, Val::U(n)) => {
            if matches!(n, 0 | 90 | 180 | 270) {
                Ok(())
            } else {
                bad(Code::OutOfRange, "0, 90, 180 or 270")
            }
        }
        (LimitsMemoryMaxBytes | LimitsPidsMax | LimitsCpuPercent, Val::Opt(o)) => {
            match (o, f.range()) {
                (Some(n), Some((lo, hi))) if *n < lo || *n > hi => {
                    bad(Code::OutOfRange, &format!("{lo}..={hi}"))
                }
                _ => Ok(()),
            }
        }
        (ViewportDefaultCrop, Val::Rect(r)) => match r {
            Some([x, y, w, h])
                if *w == 0
                    || *h == 0
                    || u32::from(*x) + u32::from(*w) > u32::from(u16::MAX)
                    || u32::from(*y) + u32::from(*h) > u32::from(u16::MAX) =>
            {
                bad(Code::OutOfRange, "a crop has an area inside 16 bits")
            }
            _ => Ok(()),
        },
        (ViewportDefaultFit, Val::Pair(p)) => match p {
            Some((w, h)) if *w < 16 || *h < 16 || *w > MAX_SIDE || *h > MAX_SIDE => {
                bad(Code::OutOfRange, "16..=4096")
            }
            _ => Ok(()),
        },
        (_, Val::U(n)) => match f.range() {
            Some((lo, hi)) if *n < lo || *n > hi => bad(Code::OutOfRange, &format!("{lo}..={hi}")),
            Some(_) => Ok(()),
            None => bad(Code::BadType, "not an integer setting"),
        },
        _ => bad(Code::BadType, "the value has the wrong type"),
    }
}

/// Relations between fields of one settings value.
fn check_relations(s: &ComputerSettings) -> Result<(), SettingsError> {
    let d = &s.display;
    let bad =
        |field: &str, detail: &str| Err(SettingsError::new(field, Code::Inconsistent, detail));
    if d.width > d.max_width {
        return bad("display.width", "wider than display.max_width");
    }
    if d.height > d.max_height {
        return bad("display.height", "taller than display.max_height");
    }
    if u32::from(d.width) * u32::from(d.height) > d.max_pixels {
        return bad(
            "display.width",
            "width x height is more than display.max_pixels",
        );
    }
    if s.limits.takeover_idle_timeout_secs > s.limits.max_takeover_secs {
        return bad(
            "limits.takeover_idle_timeout_secs",
            "longer than limits.max_takeover_secs",
        );
    }
    if s.input.rate_burst > s.input.rate_per_second.saturating_mul(60) {
        return bad(
            "input.rate_burst",
            "more than a minute's worth of input.rate_per_second",
        );
    }
    Ok(())
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::field_reassign_with_default
)]
mod tests {
    use super::*;

    fn patch(v: Value) -> SettingsPatch {
        SettingsPatch::from_json(&v).unwrap()
    }

    fn op(s: &ComputerSettings, v: Value) -> Result<Plan, SettingsError> {
        plan(s, &patch(v), Who::Token(Scope::Operator))
    }

    #[test]
    fn defaults_are_valid_and_round_trip_through_json() {
        let s = ComputerSettings::default();
        check_relations(&s).unwrap();
        let j = s.to_json();
        assert_eq!(j["display"]["width"], 1280);
        assert_eq!(j["display"]["preset"], "custom");
        assert_eq!(j["viewport"]["resize_policy"], "control");
        // Every field of the JSON form parses back to the value it came from.
        let mut fields = SettingsPatch::default();
        for f in Field::ALL {
            fields = fields.with(f, s.get(f));
        }
        let p = plan(&s, &fields, Who::Create).unwrap();
        assert!(p.is_noop());
        assert_eq!(p.next, s);
    }

    #[test]
    fn names_are_unique_and_parse_back() {
        let mut seen = std::collections::HashSet::new();
        for f in Field::ALL {
            assert!(seen.insert(f.name()), "{f:?}");
            assert_eq!(Field::parse(f.name()), Some(f));
        }
        assert_eq!(Field::parse("display.nothing"), None);
        assert_eq!(Field::ALL.len(), 33);
    }

    #[test]
    fn json_is_strict() {
        for (bad, field, code) in [
            (json!([]), "", Code::BadType),
            (json!("x"), "", Code::BadType),
            (json!({"nothing": {}}), "nothing", Code::UnknownField),
            (json!({"display": 5}), "display", Code::BadType),
            (
                json!({"display": {"nothing": 1}}),
                "display.nothing",
                Code::UnknownField,
            ),
            (
                json!({"display": {"width": "1280"}}),
                "display.width",
                Code::BadType,
            ),
            (
                json!({"display": {"width": 1280.5}}),
                "display.width",
                Code::BadType,
            ),
            (
                json!({"display": {"width": 1280.0}}),
                "display.width",
                Code::BadType,
            ),
            (
                json!({"display": {"width": -5}}),
                "display.width",
                Code::BadType,
            ),
            (
                json!({"display": {"width": null}}),
                "display.width",
                Code::BadType,
            ),
            (
                json!({"display": {"width": true}}),
                "display.width",
                Code::BadType,
            ),
            (
                json!({"display": {"width": 0}}),
                "display.width",
                Code::OutOfRange,
            ),
            (
                json!({"display": {"width": 159}}),
                "display.width",
                Code::OutOfRange,
            ),
            (
                json!({"display": {"width": 4097}}),
                "display.width",
                Code::OutOfRange,
            ),
            (
                json!({"display": {"width": u64::MAX}}),
                "display.width",
                Code::OutOfRange,
            ),
            (
                json!({"display": {"width": 1e30}}),
                "display.width",
                Code::BadType,
            ),
            (
                json!({"display": {"dpi": 47}}),
                "display.dpi",
                Code::OutOfRange,
            ),
            (
                json!({"display": {"dpi": 481}}),
                "display.dpi",
                Code::OutOfRange,
            ),
            (
                json!({"display": {"rotation": 45}}),
                "display.rotation",
                Code::OutOfRange,
            ),
            (
                json!({"display": {"rotation": "90"}}),
                "display.rotation",
                Code::BadType,
            ),
            (
                json!({"display": {"preset": "huge"}}),
                "display.preset",
                Code::OutOfRange,
            ),
            (
                json!({"display": {"preset": 5}}),
                "display.preset",
                Code::BadType,
            ),
            (
                json!({"display": {"scale_percent": 10}}),
                "display.scale_percent",
                Code::OutOfRange,
            ),
            (
                json!({"display": {"refresh_hz": 0}}),
                "display.refresh_hz",
                Code::OutOfRange,
            ),
            (
                json!({"stream": {"max_fps": 0}}),
                "stream.max_fps",
                Code::OutOfRange,
            ),
            (
                json!({"stream": {"max_fps": 100000}}),
                "stream.max_fps",
                Code::OutOfRange,
            ),
            (
                json!({"stream": {"allow_zrle": 1}}),
                "stream.allow_zrle",
                Code::BadType,
            ),
            (
                json!({"viewport": {"resize_policy": "anyone"}}),
                "viewport.resize_policy",
                Code::OutOfRange,
            ),
            (
                json!({"viewport": {"resize_policy": 1}}),
                "viewport.resize_policy",
                Code::BadType,
            ),
            (
                json!({"viewport": {"default_view": {"scale_percent": 9}}}),
                "viewport.default_view.scale_percent",
                Code::OutOfRange,
            ),
            (
                json!({"viewport": {"default_view": {"crop": {"x": 0, "y": 0, "w": 0, "h": 5}}}}),
                "viewport.default_view.crop",
                Code::OutOfRange,
            ),
            (
                json!({"viewport": {"default_view": {"crop": {"x": 0, "y": 0, "w": 5}}}}),
                "viewport.default_view.crop",
                Code::BadType,
            ),
            (
                json!({"viewport": {"default_view": {"crop": {"x": 65535, "y": 0, "w": 5, "h": 5}}}}),
                "viewport.default_view.crop",
                Code::OutOfRange,
            ),
            (
                json!({"viewport": {"default_view": {"crop": {"x": 0, "y": 0, "w": 5, "h": 5, "z": 1}}}}),
                "viewport.default_view.crop",
                Code::BadType,
            ),
            (
                json!({"viewport": {"default_view": {"fit": {"w": 8, "h": 100}}}}),
                "viewport.default_view.fit",
                Code::OutOfRange,
            ),
            (
                json!({"viewport": {"default_view": {"nothing": 1}}}),
                "viewport.default_view.nothing",
                Code::UnknownField,
            ),
            (
                json!({"limits": {"memory_max_bytes": 1}}),
                "limits.memory_max_bytes",
                Code::OutOfRange,
            ),
            (
                json!({"limits": {"memory_max_bytes": "4G"}}),
                "limits.memory_max_bytes",
                Code::BadType,
            ),
            (
                json!({"limits": {"max_streams": 65}}),
                "limits.max_streams",
                Code::OutOfRange,
            ),
            (json!({"adjustable": "memory"}), "adjustable", Code::BadType),
            (
                json!({"adjustable": ["everything"]}),
                "adjustable",
                Code::UnknownField,
            ),
        ] {
            let e = SettingsPatch::from_json(&bad).unwrap_err();
            assert_eq!((e.field.as_str(), e.code), (field, code), "{bad}");
        }
        // And the good ones.
        let p = patch(json!({
            "display": {"preset": "phone-portrait", "dpi": 144, "rotation": 270},
            "viewport": {"default_view": {"crop": null, "fit": {"w": 390, "h": 844}}},
            "limits": {"memory_max_bytes": null},
        }));
        assert!(p.set.contains(&(Field::DisplayWidth, Val::U(390))));
        assert!(p.set.contains(&(Field::DisplayHeight, Val::U(844))));
        assert!(p
            .set
            .contains(&(Field::LimitsMemoryMaxBytes, Val::Opt(None))));
        assert!(patch(json!({})).is_empty());
    }

    #[test]
    fn presets_scale_and_explicit_fields() {
        let s = ComputerSettings::default();
        for p in PRESETS {
            let plan = op(&s, json!({"display": {"preset": p.name}})).unwrap();
            assert_eq!(
                (plan.next.display.width, plan.next.display.height),
                (p.width, p.height),
                "{}",
                p.name
            );
            assert_eq!(plan.next.to_json()["display"]["preset"], p.name);
        }
        // Explicit width beats the preset's.
        let plan = op(
            &s,
            json!({"display": {"preset": "phone-portrait", "width": 412}}),
        )
        .unwrap();
        assert_eq!(
            (plan.next.display.width, plan.next.display.height),
            (412, 844)
        );
        // scale_percent sets dpi; 200 percent is 192 dpi and is reported back as 200.
        let plan = op(&s, json!({"display": {"scale_percent": 200}})).unwrap();
        assert_eq!(plan.next.display.dpi, 192);
        assert_eq!(plan.next.scale_percent(), 200);
        // "custom" changes nothing by itself.
        assert!(op(&s, json!({"display": {"preset": "custom"}}))
            .unwrap()
            .is_noop());
    }

    #[test]
    fn rotation_swaps_the_sides_unless_a_size_is_given() {
        let s = ComputerSettings::default();
        let p = op(&s, json!({"display": {"rotation": 90}})).unwrap();
        assert_eq!((p.next.display.width, p.next.display.height), (800, 1280));
        assert!(p.changes_geometry());
        let names: Vec<_> = p.changes.iter().map(|c| c.field.name()).collect();
        assert_eq!(
            names,
            ["display.rotation", "display.width", "display.height"]
        );
        // 270 -> 90 is a half turn: nothing swaps.
        let again = op(&p.next, json!({"display": {"rotation": 270}})).unwrap();
        assert_eq!(
            (again.next.display.width, again.next.display.height),
            (800, 1280)
        );
        // Back to 0 from 90 swaps again.
        let back = op(&p.next, json!({"display": {"rotation": 0}})).unwrap();
        assert_eq!(
            (back.next.display.width, back.next.display.height),
            (1280, 800)
        );
        // A half turn from 0 only records the rotation.
        let half = op(&s, json!({"display": {"rotation": 180}})).unwrap();
        assert_eq!(
            (half.next.display.width, half.next.display.height),
            (1280, 800)
        );
        assert!(!half.touches_display());
        // A rotation together with a size: the size given wins and nothing is swapped.
        let both = op(
            &s,
            json!({"display": {"rotation": 90, "width": 500, "height": 400}}),
        )
        .unwrap();
        assert_eq!(
            (both.next.display.width, both.next.display.height),
            (500, 400)
        );
        // The swapped size must still fit the allocation.
        let mut tight = s.clone();
        tight.display.max_width = 1300;
        tight.display.max_height = 900;
        let e = op(&tight, json!({"display": {"rotation": 90}})).unwrap_err();
        assert_eq!(e.code, Code::Inconsistent);
    }

    #[test]
    fn relations_are_checked_on_the_result() {
        let s = ComputerSettings::default();
        for (patch, field) in [
            (json!({"display": {"width": 2561}}), "display.width"),
            (json!({"display": {"height": 2561}}), "display.height"),
            (
                json!({"display": {"width": 2560, "height": 2000}}),
                "display.width",
            ),
            (json!({"display": {"max_pixels": 100000}}), "display.width"),
            (
                json!({"limits": {"max_takeover_secs": 100}}),
                "limits.takeover_idle_timeout_secs",
            ),
            (
                json!({"input": {"rate_per_second": 1, "rate_burst": 61}}),
                "input.rate_burst",
            ),
        ] {
            let e = op(&s, patch.clone()).unwrap_err();
            assert_eq!(
                (e.field.as_str(), e.code),
                (field, Code::Inconsistent),
                "{patch}"
            );
        }
    }

    #[test]
    fn a_takeover_idle_longer_than_the_takeover_is_refused_at_creation() {
        let p = patch(json!({"limits": {"takeover_idle_timeout_secs": 3000}}));
        let e = plan(&ComputerSettings::default(), &p, Who::Create).unwrap_err();
        assert_eq!(
            (e.field.as_str(), e.code),
            ("limits.takeover_idle_timeout_secs", Code::Inconsistent)
        );
    }

    #[test]
    fn scopes_decide_who_changes_what() {
        let s = ComputerSettings::default();
        let by = |scope, v: Value| plan(&s, &patch(v), Who::Token(scope));
        // View, agent: nothing.
        for scope in [Scope::View, Scope::Agent] {
            for v in [
                json!({"display": {"dpi": 120}}),
                json!({"viewport": {"default_view": {"scale_percent": 50}}}),
                json!({"stream": {"max_fps": 10}}),
            ] {
                let e = by(scope, v.clone()).unwrap_err();
                assert_eq!(e.code, Code::Forbidden, "{scope:?} {v}");
            }
        }
        // Control: the view side and, under the default policy, the display.
        assert!(by(Scope::Control, json!({"viewport": {"default_view": {"scale_percent": 50, "rotation": 90, "crop": {"x":0,"y":0,"w":300,"h":200}, "fit": null}}})).is_ok());
        assert!(by(Scope::Control, json!({"display": {"width": 1000, "height": 700, "dpi": 120, "refresh_hz": 30, "rotation": 90}})).is_ok());
        for (v, field) in [
            (json!({"stream": {"max_fps": 10}}), "stream.max_fps"),
            (
                json!({"stream": {"allow_zrle": false}}),
                "stream.allow_zrle",
            ),
            (json!({"input": {"touch": false}}), "input.touch"),
            (
                json!({"input": {"rate_per_second": 10}}),
                "input.rate_per_second",
            ),
            (json!({"limits": {"max_streams": 1}}), "limits.max_streams"),
            (json!({"limits": {"pids_max": 100}}), "limits.pids_max"),
            (
                json!({"limits": {"max_lifetime_secs": 100}}),
                "limits.max_lifetime_secs",
            ),
            (
                json!({"viewport": {"resize_policy": "locked"}}),
                "viewport.resize_policy",
            ),
            (
                json!({"viewport": {"allow_view_requests": false}}),
                "viewport.allow_view_requests",
            ),
            (
                json!({"display": {"max_pixels": 1000000}}),
                "display.max_pixels",
            ),
        ] {
            let e = by(Scope::Control, v.clone()).unwrap_err();
            assert_eq!((e.field.as_str(), e.code), (field, Code::Forbidden), "{v}");
        }
        // A control token may not touch the display when the policy is operator-only.
        let mut op_only = s.clone();
        op_only.viewport.resize_policy = ResizePolicy::Operator;
        let e = plan(
            &op_only,
            &patch(json!({"display": {"width": 1000}})),
            Who::Token(Scope::Control),
        )
        .unwrap_err();
        assert_eq!(
            (e.field.as_str(), e.code),
            ("display.width", Code::Forbidden)
        );
        assert!(plan(
            &op_only,
            &patch(json!({"display": {"width": 1000}})),
            Who::Token(Scope::Operator)
        )
        .is_ok());
        // Setting a field to the value it already has needs no right at all.
        assert!(by(Scope::View, json!({"stream": {"max_fps": 30}}))
            .unwrap()
            .is_noop());
        // Create-only fields are immutable for everyone, the operator included.
        for v in [
            json!({"display": {"max_width": 3000}}),
            json!({"display": {"max_height": 3000}}),
        ] {
            let e = by(Scope::Operator, v).unwrap_err();
            assert_eq!(e.code, Code::Immutable);
        }
        let mut with_adj = SettingsPatch::default();
        with_adj.adjustable = Some(AdjKey::ALL.into_iter().collect());
        let e = plan(&s, &with_adj, Who::Token(Scope::Operator)).unwrap_err();
        assert_eq!((e.field.as_str(), e.code), ("adjustable", Code::Immutable));
    }

    #[test]
    fn hardening_can_tighten_but_not_loosen_unless_adjustable() {
        let s = ComputerSettings::default();
        // Tightening works, and then going back is a loosening.
        for (tighter, looser, field) in [
            (
                json!({"limits": {"memory_max_bytes": 1u64 << 30}}),
                json!({"limits": {"memory_max_bytes": 2u64 << 30}}),
                "limits.memory_max_bytes",
            ),
            (
                json!({"limits": {"pids_max": 100}}),
                json!({"limits": {"pids_max": 101}}),
                "limits.pids_max",
            ),
            (
                json!({"limits": {"cpu_percent": 100}}),
                json!({"limits": {"cpu_percent": 200}}),
                "limits.cpu_percent",
            ),
            (
                json!({"limits": {"max_streams": 2}}),
                json!({"limits": {"max_streams": 3}}),
                "limits.max_streams",
            ),
            (
                json!({"limits": {"idle_timeout_secs": 60}}),
                json!({"limits": {"idle_timeout_secs": 61}}),
                "limits.idle_timeout_secs",
            ),
            (
                json!({"limits": {"max_lifetime_secs": 600}}),
                json!({"limits": {"max_lifetime_secs": 601}}),
                "limits.max_lifetime_secs",
            ),
            (
                json!({"limits": {"max_takeover_secs": 600}}),
                json!({"limits": {"max_takeover_secs": 601}}),
                "limits.max_takeover_secs",
            ),
            (
                json!({"input": {"rate_per_second": 100}}),
                json!({"input": {"rate_per_second": 101}}),
                "input.rate_per_second",
            ),
            (
                json!({"input": {"rate_burst": 10}}),
                json!({"input": {"rate_burst": 11}}),
                "input.rate_burst",
            ),
            (
                json!({"input": {"touch": false}}),
                json!({"input": {"touch": true}}),
                "input.touch",
            ),
            (
                json!({"display": {"max_pixels": 1_100_000}}),
                json!({"display": {"max_pixels": 1_100_001}}),
                "display.max_pixels",
            ),
            (
                json!({"viewport": {"resize_policy": "operator"}}),
                json!({"viewport": {"resize_policy": "control"}}),
                "viewport.resize_policy",
            ),
        ] {
            let t = op(&s, tighter.clone()).unwrap_or_else(|e| panic!("{tighter}: {e}"));
            let e = op(&t.next, looser.clone()).unwrap_err();
            assert_eq!(
                (e.field.as_str(), e.code),
                (field, Code::Loosens),
                "{looser}"
            );
        }
        // Going from a limit to no limit is the loosest move there is.
        let e = op(&s, json!({"limits": {"pids_max": null}})).unwrap_err();
        assert_eq!(e.code, Code::Loosens);
        let e = op(&s, json!({"limits": {"memory_max_bytes": null}})).unwrap_err();
        assert_eq!(e.code, Code::Loosens);
        // From no limit to a limit is a tightening.
        assert!(op(&s, json!({"limits": {"cpu_percent": 300}})).is_ok());
        // The lock is a tightening too, and cannot be lifted.
        let locked = op(&s, json!({"viewport": {"resize_policy": "locked"}}))
            .unwrap()
            .next;
        let e = op(&locked, json!({"viewport": {"resize_policy": "control"}})).unwrap_err();
        assert_eq!(e.code, Code::Loosens);
        let e = op(&locked, json!({"display": {"width": 1000}})).unwrap_err();
        assert_eq!(
            (e.field.as_str(), e.code),
            ("display.width", Code::SizeLocked)
        );
        let e = op(&locked, json!({"display": {"rotation": 90}})).unwrap_err();
        assert_eq!(e.code, Code::SizeLocked);
        // dpi and refresh stay open under the size lock: they are not the size.
        assert!(op(&locked, json!({"display": {"dpi": 120, "refresh_hz": 30}})).is_ok());
        // A refusal changes nothing in the plan input: plan is pure.
        assert_eq!(s, ComputerSettings::default());
        // Non-hardening fields move both ways.
        let a = op(&s, json!({"stream": {"max_fps": 5}})).unwrap();
        assert!(op(&a.next, json!({"stream": {"max_fps": 60}})).is_ok());
    }

    #[test]
    fn adjustable_fields_may_loosen_and_only_those() {
        let mut p = SettingsPatch::default();
        p.adjustable = Some([AdjKey::Pids, AdjKey::Touch].into_iter().collect());
        p = p
            .with(Field::LimitsPidsMax, Val::Opt(Some(100)))
            .with(Field::InputTouch, Val::B(false))
            .with(Field::LimitsMemoryMaxBytes, Val::Opt(Some(1 << 30)));
        let mut spec_settings = ComputerSettings::default();
        spec_settings = plan(&spec_settings, &p, Who::Create).unwrap().next;
        assert!(spec_settings.adjustable.contains(&AdjKey::Pids));
        // pids and touch may go back up; memory may not.
        assert!(op(&spec_settings, json!({"limits": {"pids_max": 5000}})).is_ok());
        assert!(op(&spec_settings, json!({"limits": {"pids_max": null}})).is_ok());
        assert!(op(&spec_settings, json!({"input": {"touch": true}})).is_ok());
        let e = op(
            &spec_settings,
            json!({"limits": {"memory_max_bytes": 2u64 << 30}}),
        )
        .unwrap_err();
        assert_eq!(e.code, Code::Loosens);
        // Adjustable does not bypass the range (a patch built by hand is checked like a parsed one).
        let big = SettingsPatch::default().with(Field::LimitsPidsMax, Val::Opt(Some(4_194_305)));
        let e = plan(&spec_settings, &big, Who::Token(Scope::Operator)).unwrap_err();
        assert_eq!(e.code, Code::OutOfRange);
    }

    #[test]
    fn creating_may_set_anything_in_range_and_grows_the_allocation_to_fit() {
        let mut spec = crate::backend::ComputerSpec::default();
        spec.width = 3840;
        spec.height = 2160;
        let s = ComputerSettings::for_spec(&spec).unwrap();
        assert_eq!((s.display.width, s.display.height), (3840, 2160));
        assert!(s.display.max_width >= 3840 && s.display.max_height >= 2160);
        assert!(u64::from(s.display.max_pixels) >= 3840 * 2160);
        // A patch at creation sets create-only fields, loosening is not a thing yet, and the
        // result is validated.
        spec.width = 1280;
        spec.height = 800;
        spec.settings = patch(json!({
            "display": {"max_width": 1920, "max_height": 1920, "max_pixels": 2_000_000, "dpi": 144},
            "stream": {"max_fps": 15},
            "adjustable": ["memory"],
        }));
        let s = ComputerSettings::for_spec(&spec).unwrap();
        assert_eq!(
            (s.display.max_width, s.display.dpi, s.stream.max_fps),
            (1920, 144, 15)
        );
        assert!(s.adjustable.contains(&AdjKey::Memory));
        // The spec's own timeouts and cgroup limits seed the settings.
        spec.max_lifetime = std::time::Duration::from_secs(600);
        spec.hardening.cgroup.limits.pids_max = Some(77);
        let s = ComputerSettings::for_spec(&spec).unwrap();
        assert_eq!(
            (s.limits.max_lifetime_secs, s.limits.pids_max),
            (600, Some(77))
        );
        // An inconsistent creation is refused naming the field.
        spec.settings = patch(json!({"display": {"max_pixels": 30_000}}));
        let e = ComputerSettings::for_spec(&spec).unwrap_err();
        assert_eq!(e.code, Code::Inconsistent);
    }

    #[test]
    fn changes_are_reported_once_per_field_with_effects_and_a_bounded_audit_detail() {
        let s = ComputerSettings::default();
        let p = op(
            &s,
            json!({
                "display": {"width": 1000, "height": 700, "dpi": 120},
                "stream": {"max_fps": 10, "burst": 2},
                "limits": {"max_streams": 2},
            }),
        )
        .unwrap();
        assert!(p.touches_display() && p.changes_geometry() && !p.touches_cgroup());
        let by_name = |n: &str| {
            p.changes
                .iter()
                .find(|c| c.field.name() == n)
                .unwrap()
                .clone()
        };
        assert_eq!(by_name("limits.max_streams").effect, Effect::NextStream);
        assert_eq!(by_name("stream.max_fps").effect, Effect::NextFrame);
        assert_eq!(by_name("display.width").effect, Effect::Immediately);
        assert_eq!(
            (by_name("display.dpi").old, by_name("display.dpi").new),
            (Val::U(96), Val::U(120))
        );
        let d = p.audit_detail();
        assert!(
            d.contains("display.width 1280->1000") && d.contains("stream.max_fps 30->10"),
            "{d}"
        );
        assert!(d.len() <= 256);
        let j = p.changes_json();
        assert!(j
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["field"] == "display.dpi" && c["new"] == 120));
        // A patch of everything still gives a detail that fits the audit's bound.
        let mut all = SettingsPatch::default();
        let mut t = s.clone();
        for f in Field::ALL {
            if f.create_only() {
                continue;
            }
            let v = match t.get(f) {
                Val::U(n) => Val::U(if f.range().is_some_and(|(lo, _)| n > lo) {
                    f.range().unwrap().0.max(1)
                } else {
                    n
                }),
                other => other,
            };
            all = all.with(f, v);
            t.put(f, v);
        }
        if let Ok(p) = plan(&s, &all, Who::Token(Scope::Operator)) {
            assert!(p.audit_detail().len() <= 256, "{}", p.audit_detail());
        }
        let long = Plan {
            next: s.clone(),
            changes: Field::ALL
                .iter()
                .map(|f| Change {
                    field: *f,
                    old: Val::U(1_000_000),
                    new: Val::U(2_000_000),
                    effect: Effect::Immediately,
                })
                .collect(),
        };
        let d = long.audit_detail();
        assert!(d.len() <= 256 && d.contains("more"), "{d}");
    }

    #[test]
    fn a_random_walk_of_patches_never_leaves_the_valid_space_or_loosens() {
        // Whatever sequence of in-range patches an operator sends, the settings stay valid, the
        // hardening fields never loosen (nothing was created adjustable), and the locked size
        // never moves once locked.
        let mut state = 0x2545_f491_4f6c_dd1du64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        let mut s = ComputerSettings::default();
        let mut locked_size: Option<(u16, u16)> = None;
        for _ in 0..3000 {
            let mut p = SettingsPatch::default();
            for _ in 0..(1 + next() % 4) {
                let f = Field::ALL[(next() % Field::ALL.len() as u64) as usize];
                if f.create_only() {
                    continue;
                }
                let v = match s.get(f) {
                    Val::U(_) => {
                        let (lo, hi) = f.range().unwrap_or((0, 0));
                        if matches!(f, Field::DisplayRotation | Field::ViewportDefaultRotation) {
                            Val::U([0, 90, 180, 270][(next() % 4) as usize])
                        } else {
                            Val::U(lo + next() % (hi - lo + 1))
                        }
                    }
                    Val::B(_) => Val::B(next() % 2 == 0),
                    Val::Policy(_) => Val::Policy(
                        [
                            ResizePolicy::Locked,
                            ResizePolicy::Operator,
                            ResizePolicy::Control,
                        ][(next() % 3) as usize],
                    ),
                    Val::Opt(_) => {
                        let (lo, hi) = f.range().unwrap_or((0, 0));
                        if next() % 4 == 0 {
                            Val::Opt(None)
                        } else {
                            Val::Opt(Some(lo + next() % (hi - lo + 1)))
                        }
                    }
                    Val::Rect(_) => Val::Rect((next() % 2 == 0).then_some([
                        (next() % 100) as u16,
                        0,
                        1 + (next() % 500) as u16,
                        1 + (next() % 500) as u16,
                    ])),
                    Val::Pair(_) => Val::Pair(
                        (next() % 2 == 0)
                            .then_some((16 + (next() % 500) as u16, 16 + (next() % 500) as u16)),
                    ),
                };
                p = p.with(f, v);
            }
            let before = s.clone();
            match plan(&s, &p, Who::Token(Scope::Operator)) {
                Ok(pl) => {
                    check_relations(&pl.next).unwrap();
                    for f in Field::ALL {
                        assert!(
                            !loosens(f, before.get(f), pl.next.get(f)),
                            "{f:?} loosened: {} -> {}",
                            before.get(f),
                            pl.next.get(f)
                        );
                        check_val(f, &pl.next.get(f)).unwrap();
                    }
                    s = pl.next;
                    if s.viewport.resize_policy == ResizePolicy::Locked && locked_size.is_none() {
                        locked_size = Some((s.display.width, s.display.height));
                    }
                    if let Some(l) = locked_size {
                        assert_eq!(
                            (s.display.width, s.display.height),
                            l,
                            "the locked size moved"
                        );
                    }
                }
                Err(_) => assert_eq!(s, before),
            }
        }
        assert!(
            locked_size.is_some(),
            "the walk never locked the size; widen it"
        );
    }
}
